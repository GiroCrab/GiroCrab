//! Restoring a backup: what the user confirms before it replaces their data (#4049).
//! The core says what goes, whether to ask and whether the answer still holds; this only words it.

use girocrab_core::Vault;
use girocrab_core::vault::RestorePreview;
use std::sync::Arc;

/// A backup that waits for the user's answer.
pub(super) struct Question {
    pub vault: Arc<Vault>,
    path: String,
    /// The state the figures in `text` belong to.
    state: String,
    pub text: String,
}

/// Restores the backup at `path`. `Some`: nothing was replaced, ask first.
pub(super) fn start(
    vault: Arc<Vault>,
    path: String,
    password: &str,
) -> Result<Option<Question>, String> {
    run(vault, path, password, None)
}

/// The user confirmed `question`. `Some`: the data has changed since, ask again.
pub(super) fn confirmed(question: Question, password: &str) -> Result<Option<Question>, String> {
    let Question {
        vault, path, state, ..
    } = question;
    run(vault, path, password, Some(state))
}

fn run(
    vault: Arc<Vault>,
    path: String,
    password: &str,
    mut state: Option<String>,
) -> Result<Option<Question>, String> {
    // A restore keeps the device's local scope, but can reassign account IDs.
    if vault.local_api_scope().map_err(|e| e.to_string())?.enabled {
        return Err("Bitte zuerst unter „Analyse“ den lokalen Zugriff ausschalten.".into());
    }
    let mut changed = false;
    loop {
        if let Some(state) = state.take() {
            let replaced = vault
                .restore_confirmed_backup(path.clone(), password.into(), state)
                .map_err(|e| e.to_string())?;
            if replaced {
                return Ok(None);
            }
            changed = true;
        }
        let preview = vault.restore_preview().map_err(|e| e.to_string())?;
        if preview.needs_confirmation {
            return Ok(Some(Question {
                text: text(&preview, changed),
                state: preview.state,
                vault,
                path,
            }));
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

    #[test]
    fn an_empty_vault_is_restored_without_a_question() {
        let (vault, backup) = vault("restore-empty");
        assert!(start(vault, backup, PASSWORD).unwrap().is_none());
    }

    #[test]
    fn own_data_without_accounts_is_named_and_kept_until_confirmed() {
        let (vault, backup) = vault("restore-ask");
        vault.create_tag("Urlaub".into(), String::new()).unwrap();
        let question = start(vault.clone(), backup, PASSWORD).unwrap().unwrap();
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
        let question = start(vault.clone(), backup, PASSWORD).unwrap().unwrap();
        vault.create_tag("Steuer".into(), String::new()).unwrap();
        let again = confirmed(question, PASSWORD).unwrap().unwrap();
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
        let question = start(vault.clone(), backup, PASSWORD).unwrap().unwrap();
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
