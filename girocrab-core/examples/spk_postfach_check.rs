//! Live test of the Sparkasse e-Postfach connector, without the app and
//! without a vault. Prints the mailbox's accounts and downloads the new
//! documents (your own data, nothing is sent anywhere but to the bank).
//!
//! The first run asks for one pushTAN approval ("Gerät speichern" — the
//! registered device is then trusted for about a year). The connector state
//! (trust cookies + known documents) goes to `SPK_STATE`, so later runs
//! log in silently and only fetch documents they have not seen.
//!
//! ```sh
//! read -s SPK_PIN; export SPK_PIN
//! SPK_LOGIN='12345user' SPK_STATE=/tmp/spk-state.json \
//!   cargo run -q -p girocrab-core --example spk_postfach_check
//! ```
//!
//! `SPK_KEY` overrides the bank (`spk:<blz>:<host>`, default Sparkasse
//! Bremen), `SPK_IBAN` limits the fetch to statements of that account.
use girocrab_core::connectors::Documents;
use girocrab_core::connectors::{BankConnector, ChallengeResponse, ConnectContext, Phase};
use girocrab_core::secret::{SecretJson, SecretString};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| {
        eprintln!("{key} fehlt");
        std::process::exit(2)
    })
}

fn load_state(path: &str) -> SecretJson {
    match std::fs::read_to_string(path) {
        Ok(s) => SecretJson::from_text(s),
        Err(_) => SecretJson::default(),
    }
}

fn save_state(path: &str, state: Option<&SecretJson>, connector: &dyn BankConnector) {
    let s = state
        .cloned()
        .or_else(|| connector.state_after_failed_fetch());
    if let Some(s) = s
        && let Ok(v) = s.decode::<serde_json::Value>()
        && let Err(e) = std::fs::write(path, v.to_string())
    {
        eprintln!("State nicht gespeichert ({path}): {e}");
    }
}

#[tokio::main]
async fn main() {
    let key =
        std::env::var("SPK_KEY").unwrap_or_else(|_| "spk:29050101:www.sparkasse-bremen.de".into());
    let state_path =
        std::env::var("SPK_STATE").unwrap_or_else(|_| "/tmp/spk-postfach-state.json".into());
    let mut ctx = ConnectContext {
        connection_id: 0,
        login_name: env("SPK_LOGIN"),
        secret: SecretString::new(env("SPK_PIN")),
        state: load_state(&state_path),
        ..Default::default()
    };
    if let Ok(iban) = std::env::var("SPK_IBAN") {
        ctx.documents = Documents::StatementsOnly(iban);
    }

    let mut c: Box<dyn BankConnector> = Box::new(
        girocrab_core::connectors::sparkasse_postfach::SparkassePostfachConnector::for_key(&key),
    );

    match c.begin(&ctx).await {
        Ok(Phase::Ready) => eprintln!("Anmeldung ohne Freigabe (Gerät ist gespeichert)"),
        Ok(Phase::Challenge(_) | Phase::Pending(_)) => {
            eprintln!("Freigabe in der pushTAN-App nötig — bitte jetzt bestätigen …");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                match c.respond(&ctx, ChallengeResponse::Poll).await {
                    Ok(Phase::Ready) => {
                        eprintln!("Freigabe erteilt, Gerät registriert.");
                        break;
                    }
                    Ok(Phase::Pending(_)) | Ok(Phase::Challenge(_)) => {
                        if std::time::Instant::now() > deadline {
                            eprintln!("Zeitüberschreitung: Freigabe kam nicht.");
                            save_state(&state_path, None, &*c);
                            std::process::exit(1);
                        }
                    }
                    Ok(_) => {
                        eprintln!("Unerwarteter Anmeldeschritt");
                        std::process::exit(1)
                    }
                    Err(e) => {
                        eprintln!("Freigabe fehlgeschlagen: {e}");
                        save_state(&state_path, None, &*c);
                        std::process::exit(1);
                    }
                }
            }
        }
        Ok(_) => {
            eprintln!("Unerwartete Rückfrage des Anbieters");
            std::process::exit(1)
        }
        Err(e) => {
            eprintln!("Anmeldung fehlgeschlagen: {e}");
            save_state(&state_path, None, &*c);
            std::process::exit(1);
        }
    }

    // First pass without documents: which accounts the mailbox names.
    let probe = match c.fetch(&ctx).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Kontenliste fehlgeschlagen: {e}");
            save_state(&state_path, None, &*c);
            std::process::exit(1);
        }
    };
    for a in &probe.accounts {
        println!("Konto {} ({})", a.iban, a.name);
    }
    save_state(&state_path, probe.state.as_ref(), &*c);
    if probe.accounts.is_empty() {
        println!("Keine Konten im Postfach gefunden (Abruf der Hinweise läuft trotzdem).");
    }

    // Second pass: every account's new documents (or the one from SPK_IBAN).
    if !matches!(ctx.documents, Documents::StatementsOnly(_)) {
        ctx.documents = Documents::On {
            statements: probe.accounts.iter().map(|a| a.iban.clone()).collect(),
            catchup_since: None,
        };
    }
    let r = match c.fetch(&ctx).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Abruf fehlgeschlagen: {e}");
            save_state(&state_path, None, &*c);
            std::process::exit(1);
        }
    };
    save_state(&state_path, r.state.as_ref(), &*c);
    c.finish(&ctx).await;

    for w in &r.warnings {
        eprintln!("Warnung: {w}");
    }
    if r.documents.is_empty() {
        println!("Keine neuen Dokumente.");
    }
    let out = std::env::var("SPK_OUT").ok();
    for d in &r.documents {
        println!(
            "{} {}: {} ({} B, {})",
            d.date,
            d.account_ref,
            d.title,
            d.bytes.len(),
            d.mime_type
        );
        if let Some(dir) = &out {
            let name = format!("{}/{}-{}.pdf", dir, d.date, d.title.replace('/', "-"));
            match std::fs::write(&name, &d.bytes) {
                Ok(_) => println!("  → {name}"),
                Err(e) => eprintln!("  speichern fehlgeschlagen: {e}"),
            }
        }
    }
}
