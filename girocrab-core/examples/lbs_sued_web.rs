//! Local test of the LBS Süd connector, without the app and without a vault.
//! Prints balances and bookings to stdout (your own data, nothing is stored
//! or sent anywhere but to the LBS).
//!
//! ```sh
//! read -s LBS_PIN; export LBS_PIN
//! LBS_LOGIN='…' cargo run -q -p girocrab-core --example lbs_sued_web
//! ```
//!
//! `SUMMARY=<file>` also writes a summary without numbers, names or amounts.
use std::fmt::Write;

use girocrab_core::connectors::lbs_sued::LbsSuedConnector;
use girocrab_core::connectors::{BankConnector, ConnectContext, Phase};
use girocrab_core::money::format_cents;
use girocrab_core::secret::SecretString;

fn eur(cents: i64) -> String {
    format_cents(cents, "EUR".into())
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| {
        eprintln!("{key} fehlt");
        std::process::exit(2)
    })
}

#[tokio::main]
async fn main() {
    let ctx = ConnectContext {
        connection_id: 0,
        login_name: env("LBS_LOGIN"),
        secret: SecretString::new(env("LBS_PIN")),
        since: "1990-01-01".into(),
        ..Default::default()
    };
    let mut c = LbsSuedConnector::new();
    match c.begin(&ctx).await {
        Ok(Phase::Ready) => println!("Anmeldung ok"),
        Ok(_) => {
            eprintln!("Unerwartete Rückfrage");
            std::process::exit(1)
        }
        Err(e) => {
            eprintln!("Anmeldung fehlgeschlagen: {e}");
            c.finish(&ctx).await;
            std::process::exit(1)
        }
    }
    let result = c.fetch(&ctx).await;
    c.finish(&ctx).await;
    let r = match result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Abruf fehlgeschlagen: {e}");
            std::process::exit(1)
        }
    };
    let mut summary = format!("warnings={}\n", r.warnings.len());
    for a in &r.accounts {
        let bookings: Vec<_> = r
            .transactions
            .iter()
            .filter(|t| t.account_ref == a.external_ref)
            .collect();
        let known = r.balances_reported.contains(&a.external_ref);
        let sum: i64 = bookings.iter().map(|t| t.amount_cents).sum();
        println!(
            "\n{} · {} · Kontostand {} ({})",
            a.name,
            a.account_number,
            if known {
                eur(a.balance_cents)
            } else {
                "nicht angezeigt".into()
            },
            a.balance_date
        );
        for t in bookings.iter().take(6) {
            println!(
                "  {}  {:>14}  {}",
                t.booking_date,
                eur(t.amount_cents),
                t.counterparty
            );
        }
        // the balance of a loan may already carry the month's interest
        let interest = bookings
            .iter()
            .filter(|t| format!("{}{}", t.counterparty, t.purpose).contains("Zinsen"))
            .map(|t| t.amount_cents.abs())
            .max()
            .unwrap_or(0);
        let gap = a.balance_cents - sum;
        let explained = known && gap.abs() <= interest;
        println!(
            "  … {} Umsätze insgesamt, Summe {}",
            bookings.len(),
            eur(sum)
        );
        if known {
            println!(
                "  Kontostand minus Summe: {}{}",
                eur(gap),
                if explained {
                    " (höchstens eine Zinsrate ✓)"
                } else {
                    ""
                }
            );
        }
        let _ = writeln!(
            summary,
            "kind={:?} balance_known={known} bookings={} gap_within_interest={explained}",
            a.kind,
            bookings.len()
        );
    }
    for w in &r.warnings {
        println!("Warnung: {w}");
        let masked: String = w
            .chars()
            .map(|c| if c.is_ascii_digit() { '9' } else { c })
            .collect();
        let _ = writeln!(summary, "warning: {masked}");
    }
    if let Ok(path) = std::env::var("SUMMARY")
        && let Err(e) = std::fs::write(path, summary)
    {
        eprintln!("Zusammenfassung nicht geschrieben: {e}");
    }
}
