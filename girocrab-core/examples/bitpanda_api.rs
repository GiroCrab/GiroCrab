//! Local test of the Bitpanda connector, without the app and without a vault.
//! Prints the accounts, the depot positions and the bookings to stdout (your
//! own data, nothing is stored or sent anywhere but to Bitpanda).
//!
//! ```sh
//! read -s BITPANDA_API_KEY
//! export BITPANDA_API_KEY
//! SINCE=2000-01-01 cargo run -q -p girocrab-core --example bitpanda_api
//! ```
//!
//! Without `SINCE` the whole history is fetched. At the end the bookings of
//! each fiat wallet are added up and compared with its balance.
use std::collections::BTreeMap;

use girocrab_core::connectors::bitpanda::BitpandaConnector;
use girocrab_core::connectors::{BankConnector, ConnectContext, Phase};
use girocrab_core::money::format_cents;
use girocrab_core::secret::SecretString;

#[tokio::main]
async fn main() {
    let key = std::env::var("BITPANDA_API_KEY").unwrap_or_else(|_| {
        eprintln!("BITPANDA_API_KEY fehlt");
        std::process::exit(2)
    });
    let ctx = ConnectContext {
        connection_id: 0,
        secret: SecretString::new(key),
        since: std::env::var("SINCE").unwrap_or_else(|_| "2000-01-01".into()),
        ..Default::default()
    };
    let mut c = BitpandaConnector::new();
    match c.begin(&ctx).await {
        Ok(Phase::Ready) => eprintln!("Anmeldung ok (seit {})", ctx.since),
        Ok(_) => {
            eprintln!("Unerwartete Rückfrage");
            std::process::exit(1)
        }
        Err(e) => {
            eprintln!("Anmeldung fehlgeschlagen: {e}");
            std::process::exit(1)
        }
    }
    let r = match c.fetch(&ctx).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Abruf fehlgeschlagen: {e}");
            std::process::exit(1)
        }
    };
    c.finish(&ctx).await;
    for a in &r.accounts {
        println!(
            "Konto {} „{}“ {:?}: Saldo {}",
            a.external_ref,
            a.name,
            a.kind,
            format_cents(a.balance_cents, a.currency.clone())
        );
    }
    for h in &r.holdings {
        let p = &h.holding;
        println!(
            "Position {:<28} {:>14} Stück  ISIN {:<12} Ticker {:<6} Kurs {:>12}  Wert {:>12}  Einstand {:>12}",
            p.name,
            p.quantity,
            p.isin,
            p.wkn,
            format_cents(p.current_price_cents, "EUR".into()),
            format_cents(p.value_cents, "EUR".into()),
            format_cents(p.purchase_price_cents, "EUR".into())
        );
    }
    let mut sums: BTreeMap<&str, i64> = BTreeMap::new();
    for t in &r.transactions {
        *sums.entry(t.account_ref.as_str()).or_default() += t.amount_cents;
        println!(
            "{}  {:>12}  {} | {} | {}",
            t.booking_date,
            format_cents(t.amount_cents, t.currency.clone()),
            t.purpose,
            t.booking_text,
            t.external_id
        );
    }
    eprintln!(
        "{} Buchungen, {} Positionen",
        r.transactions.len(),
        r.holdings.len()
    );
    for a in r
        .accounts
        .iter()
        .filter(|a| a.external_ref.starts_with("bitpanda:fiat:"))
    {
        let sum = sums
            .get(a.external_ref.as_str())
            .copied()
            .unwrap_or_default();
        eprintln!(
            "{}: Summe der Buchungen {} – Saldo {}{}",
            a.name,
            format_cents(sum, a.currency.clone()),
            format_cents(a.balance_cents, a.currency.clone()),
            if sum == a.balance_cents {
                " ✓"
            } else {
                "  (weicht ab; bei SINCE nach Kontoeröffnung erwartet)"
            }
        );
    }
}
