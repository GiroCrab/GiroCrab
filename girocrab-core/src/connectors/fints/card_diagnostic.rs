//! Opt-in local diagnostics for the card entry reported in issue #1834.

const DATE: &str = "2026-11-18";

fn enabled() -> bool {
    cfg!(target_os = "macos") && std::env::var("GIROCRAB_DIAG_1834").as_deref() == Ok("1")
}

pub(super) fn since(ctx: &super::ConnectContext, account: &str) -> Option<&'static str> {
    (enabled() && ctx.only_account.as_deref() == Some(account)).then_some(DATE)
}

pub(super) fn request(format: &str, from: &str) {
    if enabled() {
        eprintln!("GiroCrab #1834: {format} angefragt, Startdatum={from:?}");
    }
}

pub(super) fn entry(
    format: &str,
    date: &str,
    amount: i64,
    currency: &str,
    [status, direction, reversal, reference]: [&str; 4],
) {
    if !enabled() || date != DATE || amount != 5000 || currency != "EUR" {
        return;
    }
    let reference = match reference.trim() {
        "" => "leer",
        "NONREF" => "NONREF",
        "NOTPROVIDED" => "NOTPROVIDED",
        _ => "vorhanden",
    };
    eprintln!(
        "GiroCrab #1834: Treffer {format}, Status={status}, Soll/Haben={direction}, Storno={reversal}, Referenz={reference}"
    );
}

// Only fixed protocol values may leave the parser in a diagnostic line.
pub(super) fn code<'a>(value: &str, allowed: &[&'a str]) -> &'a str {
    let value = value.trim();
    if value.is_empty() {
        return "fehlt";
    }
    allowed
        .iter()
        .copied()
        .find(|code| *code == value)
        .unwrap_or("unbekannt")
}
