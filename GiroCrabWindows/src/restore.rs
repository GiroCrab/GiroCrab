//! Restoring a backup: what the user confirms before it replaces their data (#4049).
//! The core says what goes, whether to ask and whether the answer still holds; this only words it.

use girocrab_core::Vault;
use girocrab_core::vault::RestorePreview;
use std::sync::Arc;

/// A backup that waits for the user's answer.
pub(super) struct Question {
    pub vault: Arc<Vault>,
    pub(super) path: String,
    /// The state the figures in `text` belong to.
    state: String,
    /// The explicit legacy RAH-10 decision already given, if any.
    legacy: Option<bool>,
    pub text: String,
}

/// Why a restore stopped without replacing anything.
pub(super) enum Stop {
    /// Nothing was replaced yet: ask whether to replace what `text` lists (#4049).
    Question(Question),
    /// A legacy backup carries device-bound RAH-10 keys: ask before adopting them (GCI-FD-2).
    Legacy { prompt: String, path: String },
    /// The restore replaced the vault and has a notice to show with its success message.
    Done { notice: String },
}

/// Restores the backup at `path`. `Some`: nothing was replaced, ask first.
pub(super) fn start(
    vault: Arc<Vault>,
    path: String,
    password: &str,
) -> Result<Option<Stop>, String> {
    run(vault, path, password, None, None)
}

/// The user confirmed `question`. `Some`: the data has changed since, or the legacy
/// RAH-10 decision is required, ask again.
pub(super) fn confirmed(
    question: Question,
    password: &str,
) -> Result<Option<Stop>, String> {
    let Question {
        vault,
        path,
        state,
        legacy,
        ..
    } = question;
    run(vault, path, password, Some(state), legacy)
}

/// The user answered the legacy RAH-10 prompt; `confirm_legacy_rah10` is their explicit choice.
pub(super) fn legacy_confirmed(
    vault: Arc<Vault>,
    path: String,
    password: &str,
    confirm_legacy_rah10: bool,
) -> Result<Option<Stop>, String> {
    run(vault, path, password, None, Some(confirm_legacy_rah10))
}

fn run(
    vault: Arc<Vault>,
    path: String,
    password: &str,
    mut state: Option<String>,
    mut legacy: Option<bool>,
) -> Result<Option<Stop>, String> {
    // A restore keeps the device's local scope, but can reassign account IDs.
    if vault.local_api_scope().map_err(|e| e.to_string())?.enabled {
        return Err("Bitte zuerst unter „Analyse“ den lokalen Zugriff ausschalten.".into());
    }
    // A legacy backup needs an explicit answer about its device-bound RAH-10 keys (GCI-FD-2)
    // before anything is replaced; without one nothing is adopted (default-deny).
    if legacy.is_none() {
        let prompt = vault
            .legacy_rah10_confirmation_message(path.clone(), password.into())
            .map_err(|e| e.to_string())?;
        if !prompt.is_empty() {
            return Ok(Some(Stop::Legacy { prompt, path }));
        }
        legacy = Some(false);
    }
    let confirm = legacy.unwrap_or(false);
    let mut changed = false;
    loop {
        if let Some(state) = state.take() {
            let outcome = vault
                .restore_confirmed_backup_with_legacy_rah10_confirmation(
                    path.clone(),
                    password.into(),
                    state,
                    confirm,
                )
                .map_err(|e| e.to_string())?;
            if outcome.replaced {
                return if outcome.notice.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(Stop::Done {
                        notice: outcome.notice,
                    }))
                };
            }
            changed = true;
        }
        let preview = vault.restore_preview().map_err(|e| e.to_string())?;
        if preview.needs_confirmation {
            return Ok(Some(Stop::Question(Question {
                text: text(&preview, changed),
                state: preview.state,
                vault,
                path,
                legacy: Some(confirm),
            })));
        }
        state = Some(preview.state);
    }
}

/// Same wording as RestoreConfirmation.swift; kinds without entries are left out.
fn text(p: &RestorePreview, changed: bool) -> String {
    let mut lines = vec![];
    if changed {
        lines.push(
            "Die Daten in diesem Tresor haben sich gerade geändert. Bitte bestätigen Sie erneut.\n"
                .to_string(),
        );
    }
    lines.push("Diese Daten werden durch den Inhalt der Sicherung ersetzt:".into());
    for (name, count) in [
        ("Konten", p.accounts),
        ("Buchungen", p.bookings),
        ("Kategorien", p.categories),
        ("Regeln", p.rules),
        ("Tags", p.tags),
        ("Belege", p.documents),
    ] {
        if count > 0 {
            lines.push(format!("{name}: {}", crate::grouped(count.into())));
        }
    }
    if p.other {
        lines.push("Weitere eigene Daten, z. B. Bankzugänge oder Vorlagen".into());
    }
    lines.push(
        "\nBank-Adressen dieses Geräts bleiben erhalten, gespeicherte PINs nur für Bankzugänge, die auch in der Sicherung stehen. Vorhandene Abrufintervalle pro Bankzugang werden aus der Sicherung übernommen. Fehlt für einen Zugang ein Intervall, gilt der bisherige globale Wert dieses Geräts."
            .into(),
    );
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "geheim1234";

    /// A new vault with the starter categories, and a backup of it.
    fn vault(tag: &str) -> (Arc<Vault>, String) {
        let path = |name: &str| {
            crate::test_tmp::path(&format!("{tag}-{name}"))
                .display()
                .to_string()
        };
        let vault = Vault::open(path("vault.sqlite"), vec![7; 32]).unwrap();
        vault.seed_starter_categories().unwrap();
        let backup = path("backup.girocrab");
        vault.write_backup(backup.clone(), PASSWORD.into()).unwrap();
        (vault, backup)
    }

    fn tags(vault: &Vault) -> usize {
        vault.list_tags().unwrap().len()
    }

    fn as_question(stop: Stop) -> Question {
        match stop {
            Stop::Question(question) => question,
            Stop::Legacy { .. } | Stop::Done { .. } => panic!("expected a replace question"),
        }
    }

    #[test]
    fn an_empty_vault_is_restored_without_a_question() {
        let (vault, backup) = vault("restore-empty");
        assert!(start(vault, backup, PASSWORD).unwrap().is_none());
    }

    #[test]
    fn own_data_without_accounts_is_named_and_kept_until_confirmed() {
        let (vault, backup) = vault("restore-ask");
        vault.create_tag("Urlaub".into(), String::new()).unwrap();
        let question = as_question(start(vault.clone(), backup, PASSWORD).unwrap().unwrap());
        assert!(question.text.contains("\nTags: 1\n"), "{}", question.text);
        assert!(!question.text.contains("Konten"), "{}", question.text);
        assert_eq!(tags(&vault), 1);
        assert!(confirmed(question, PASSWORD).unwrap().is_none());
        assert_eq!(tags(&vault), 0);
    }

    #[test]
    fn data_added_after_the_question_is_kept_and_asked_about() {
        let (vault, backup) = vault("restore-changed");
        vault.create_tag("Urlaub".into(), String::new()).unwrap();
        let question = as_question(start(vault.clone(), backup, PASSWORD).unwrap().unwrap());
        vault.create_tag("Steuer".into(), String::new()).unwrap();
        let again = as_question(confirmed(question, PASSWORD).unwrap().unwrap());
        assert!(
            again
                .text
                .starts_with("Die Daten in diesem Tresor haben sich")
        );
        assert!(again.text.contains("\nTags: 2\n"), "{}", again.text);
        assert_eq!(tags(&vault), 2);
        assert!(confirmed(again, PASSWORD).unwrap().is_none());
        assert_eq!(tags(&vault), 0);
    }

    #[test]
    fn a_wrong_password_replaces_nothing() {
        let (vault, backup) = vault("restore-password");
        vault.create_tag("Urlaub".into(), String::new()).unwrap();
        let question = as_question(start(vault.clone(), backup, PASSWORD).unwrap().unwrap());
        assert!(confirmed(question, "falsch1234").is_err());
        assert_eq!(tags(&vault), 1);
    }

    #[test]
    fn large_counts_are_grouped() {
        let preview = RestorePreview {
            bookings: 12345,
            ..Default::default()
        };
        assert!(text(&preview, false).contains("\nBuchungen: 12.345\n"));
    }
}
