//! Glue für Strg+P: die Buchungen der Liste an den Bericht des Core übergeben (#3066), HTML
//! schreiben, Browser öffnen. Bericht, Datei und Browserstart laufen auf einem Worker-Thread,
//! nie auf dem UI-Thread.

use std::sync::Arc;

use girocrab_core::export::{BookingPrintRequest, PrintReportOptions};
use girocrab_core::{BookingFilter, Vault};

use crate::daily;
use crate::print::{self, Paper};

/// Statustext, wenn im Privatmodus nichts gedruckt werden darf (wie `exportAllowed` auf Apple
/// und Linux).
pub const REFUSED: &str = "Drucken im Privatmodus nicht möglich";

/// Statustext bei gesperrtem Tresor.
pub const LOCKED: &str = "Tresor ist gesperrt. Zum Drucken bitte entsperren.";

/// Statustext, wenn der Core weniger Buchungen liefert, als die Liste zeigte: die Liste hat sich
/// geändert (z. B. eine Buchung in „Neue Umsätze“ abgehakt), bevor sie neu geladen war.
pub const CHANGED: &str =
    "Die Liste hat sich geändert. Bitte erneut drucken, sobald sie aktualisiert ist.";

/// Statustext, wenn die Liste leer ist.
pub const NOTHING: &str = "Keine Buchungen zum Drucken.";

/// Was die Liste beim Klick zeigt: der Filter, mit dem sie geladen hat, und die sichtbaren Zeilen.
pub struct ListSnapshot {
    pub filter: BookingFilter,
    /// Ids der angezeigten Zeilen (Suche, Richtung und die anderen Listenfilter schon angewendet).
    pub booking_ids: Vec<i64>,
    pub title: String,
    /// Zeitfilter der Liste (ISO), leer = gesamter Zeitraum.
    pub from_date: String,
}

/// `None` = drucken erlaubt, sonst der Statustext. `privacy` ist `privacy_on`, das einen
/// gesperrten Tresor schon einschließt; der gesperrte Tresor hat seinen eigenen Text.
pub fn refusal(privacy: bool, unlocked: bool) -> Option<&'static str> {
    if !unlocked {
        Some(LOCKED)
    } else if privacy {
        Some(REFUSED)
    } else {
        None
    }
}

/// `true`, wenn der Bericht alle angezeigten Buchungen enthält. Der Core wendet den Filter der
/// Liste erneut an und grenzt erst dann auf die Ids ein; eine Buchung, die inzwischen nicht mehr
/// passt, fehlt dann. Mit den Standardoptionen (Richtung „Alle“) zählt `booking_count` genau die
/// gefundenen Buchungen (Splitteile nicht extra).
pub fn covers_shown(booking_count: u32, shown: usize) -> bool {
    booking_count as usize >= shown
}

/// Kontoname im Kopf: das eine Konto der Liste, sonst „Alle Konten“.
pub fn account_label(shown: &[&daily::Row]) -> String {
    let mut names = shown.iter().map(|r| r.account_name.as_str());
    match names.next() {
        Some(first) if names.all(|n| n == first) => first.to_string(),
        _ => "Alle Konten".to_string(),
    }
}

/// Anfrage an den Core: Mac-Layout mit den Standardoptionen für die angezeigten Buchungen.
/// `now` = (ISO-Tag, Stunde, Minute) der lokalen Uhr, `language` die Sprache der Core-Texte.
pub fn request(
    snap: ListSnapshot,
    locale: &str,
    language: &str,
    now: (String, i8, i8),
    logo_url: Option<String>,
) -> BookingPrintRequest {
    let format = print::format_for_locale(locale, language);
    let (generated_date, hour, minute) = now;
    BookingPrintRequest {
        filter: snap.filter,
        booking_ids: Some(snap.booking_ids),
        options: PrintReportOptions::default(),
        paper: Paper::from_locale(locale).mm(),
        period_label: print::period_label(&snap.from_date, &format),
        format,
        title: snap.title,
        filter_notes: Vec::new(),
        generated_date,
        generated_time: print::time_label(hour, minute, locale),
        logo_url,
    }
}

/// Baut den Bericht auf einem Worker-Thread und öffnet ihn im Browser; das Ergebnis kommt als
/// Statustext zurück.
pub fn start(weak: slint::Weak<crate::MainWindow>, vault: Arc<Vault>, snap: ListSnapshot) {
    std::thread::spawn(move || {
        let shown = snap.booking_ids.len();
        let locale =
            print::first_locale([std::env::var("LC_ALL").ok(), std::env::var("LANG").ok()])
                .or_else(system_locale)
                .unwrap_or_default();
        let language = match girocrab_core::i18n::current() {
            girocrab_core::i18n::Lang::En => "en",
            _ => "de",
        };
        let now = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system());
        let req = request(
            snap,
            &locale,
            language,
            (now.date().to_string(), now.hour(), now.minute()),
            Some(print::logo_data_url()),
        );
        let result = vault.print_booking_report(req).map_err(|e| e.to_string());
        let msg = match result {
            Ok(report) if !covers_shown(report.booking_count, shown) => CHANGED.to_string(),
            Ok(report) => match print::write_temp(&report.html)
                .and_then(|path| print::open_in_browser(&path))
            {
                Ok(()) => "Druckansicht im Browser geöffnet.".to_string(),
                Err(e) => format!("Drucken fehlgeschlagen: {e}"),
            },
            Err(e) => format!("Drucken fehlgeschlagen: {e}"),
        };
        let _ = weak.upgrade_in_event_loop(move |win| win.set_sync_status(msg.into()));
    });
}

/// Benutzer-Locale von Windows (`en-US`), gelesen aus der Registry ohne Konsolenfenster.
#[cfg(windows)]
fn system_locale() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Control Panel\International",
            "/v",
            "LocaleName",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    print::reg_sz_value(&String::from_utf8_lossy(&out.stdout), "LocaleName")
}

/// Außerhalb von Windows reichen `LC_ALL`/`LANG`.
#[cfg(not(windows))]
fn system_locale() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> ListSnapshot {
        ListSnapshot {
            filter: BookingFilter {
                account_ids: vec![7],
                ..Default::default()
            },
            booking_ids: vec![3, 1, 2],
            title: "Girokonto".into(),
            from_date: "2026-03-01".into(),
        }
    }

    #[test]
    fn request_carries_the_list_state() {
        let r = request(
            snapshot(),
            "de-DE",
            "de",
            ("2026-12-13".into(), 21, 5),
            None,
        );
        assert_eq!(r.filter.account_ids, vec![7]);
        assert_eq!(r.booking_ids, Some(vec![3, 1, 2]));
        assert_eq!(r.title, "Girokonto");
        assert_eq!(r.period_label, "ab 01.03.2026");
        assert_eq!((r.paper.width_mm, r.paper.height_mm), (210.0, 297.0));
        assert_eq!(r.format, girocrab_core::export::PrintReportFormat::german());
        assert_eq!(r.options, PrintReportOptions::default());
        assert_eq!(
            (r.generated_date.as_str(), r.generated_time.as_str()),
            ("2026-12-13", "21:05")
        );
        assert_eq!(r.logo_url, None);
    }

    #[test]
    fn request_follows_a_us_locale() {
        let r = request(
            snapshot(),
            "en-US",
            "en",
            ("2026-12-13".into(), 21, 5),
            Some("data:x".into()),
        );
        assert_eq!((r.paper.width_mm, r.paper.height_mm), (215.9, 279.4));
        assert_eq!(r.format.date_pattern, "MM/dd/yyyy");
        assert_eq!(r.period_label, "since 03/01/2026");
        assert_eq!(r.generated_time, "9:05 PM");
        assert_eq!(r.logo_url.as_deref(), Some("data:x"));
    }

    #[test]
    fn privacy_mode_and_a_locked_vault_build_no_report() {
        assert_eq!(refusal(true, true), Some(REFUSED));
        assert_eq!(refusal(false, false), Some(LOCKED));
        // `privacy_on` is true for a locked vault: the lock text wins.
        assert_eq!(refusal(true, false), Some(LOCKED));
        assert_eq!(refusal(false, true), None);
    }

    #[test]
    fn a_report_missing_shown_bookings_is_not_opened() {
        assert!(covers_shown(3, 3));
        assert!(!covers_shown(2, 3));
        assert!(!covers_shown(0, 1));
    }

    /// The core builds the report for the ids the list shows, and only those.
    #[test]
    fn core_report_covers_the_shown_bookings() {
        let path = crate::test_tmp::path("print.sqlite");
        let v = Vault::open(path.display().to_string(), vec![7; 32]).expect("vault");
        v.seed_demo_data().expect("demo data");
        let page = v
            .list_transactions(BookingFilter {
                limit: 3,
                ..Default::default()
            })
            .unwrap();
        let ids: Vec<i64> = page.transactions.iter().map(|t| t.id).collect();
        let snap = ListSnapshot {
            filter: BookingFilter::default(),
            booking_ids: ids.clone(),
            title: "Alle Konten".into(),
            from_date: String::new(),
        };
        let report = v
            .print_booking_report(request(
                snap,
                "de-DE",
                "de",
                ("2026-12-13".into(), 9, 0),
                None,
            ))
            .unwrap();
        assert_eq!(report.booking_count as usize, ids.len());
        assert!(report.html.contains("Alle Konten"));
        assert!(report.html.contains("Gesamter Zeitraum"));
    }
}
