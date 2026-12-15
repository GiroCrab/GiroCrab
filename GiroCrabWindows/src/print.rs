//! Druckansicht der Buchungsliste: eigenständiges HTML, das der Standardbrowser druckt.
//! Den Bericht selbst baut der Core (`Vault::print_booking_report`, #3066); hier nur Format,
//! Blattgröße, Temp-Datei und Browserstart, ohne Slint- und Vault-Bezug (auf jeder Plattform testbar).

use std::io::Write;
use std::path::{Path, PathBuf};

use girocrab_core::export::{PrintReportFormat, PrintReportPaper};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    A4,
    Letter,
}

impl Paper {
    /// Letter für die Regionen US und CA (`en_US.UTF-8`, `fr-CA`), unabhängig von der Sprache, sonst A4.
    pub fn from_locale(locale: &str) -> Self {
        match region(locale) {
            Some(r) if r.eq_ignore_ascii_case("US") || r.eq_ignore_ascii_case("CA") => {
                Paper::Letter
            }
            _ => Paper::A4,
        }
    }

    /// Blattgröße in Millimetern, wie der Bericht des Core sie erwartet.
    pub fn mm(self) -> PrintReportPaper {
        match self {
            Paper::A4 => PrintReportPaper {
                width_mm: 210.0,
                height_mm: 297.0,
            },
            Paper::Letter => PrintReportPaper {
                width_mm: 215.9,
                height_mm: 279.4,
            },
        }
    }
}

/// `de_DE.UTF-8@euro` → `de_DE`.
fn base(locale: &str) -> &str {
    locale.split(['.', '@']).next().unwrap_or("")
}

fn region(locale: &str) -> Option<&str> {
    base(locale)
        .split(['_', '-'])
        .skip(1)
        .find(|p| p.len() == 2)
}

fn language(locale: &str) -> &str {
    base(locale).split(['_', '-']).next().unwrap_or("")
}

/// Zahlen- und Datumsformat der Region für den Bericht. Kleine Tabelle: Deutsch (auch als
/// Rückfall), Englisch (USA mit Monat zuerst, sonst Tag zuerst) und Französisch.
/// `language` ist die Sprache der Berichtstexte (die des Core), nicht die der Region.
pub fn format_for_locale(locale: &str, language_code: &str) -> PrintReportFormat {
    let us = region(locale).is_some_and(|r| r.eq_ignore_ascii_case("US"));
    let mut f = match language(locale).to_ascii_lowercase().as_str() {
        "en" => PrintReportFormat {
            decimal_separator: ".".into(),
            grouping_separator: ",".into(),
            symbol_before: true,
            symbol_separator: String::new(),
            date_pattern: if us { "MM/dd/yyyy" } else { "dd/MM/yyyy" }.into(),
            language: String::new(),
        },
        "fr" => PrintReportFormat {
            decimal_separator: ",".into(),
            grouping_separator: "\u{202f}".into(),
            symbol_before: false,
            symbol_separator: "\u{a0}".into(),
            date_pattern: "dd/MM/yyyy".into(),
            language: String::new(),
        },
        _ => PrintReportFormat::german(),
    };
    f.language = language_code.into();
    f
}

/// ISO-Tag (`2026-03-01`) im Muster des Formats (`dd.MM.yyyy`); unlesbar bleibt er wie er ist.
pub fn day_label(iso: &str, f: &PrintReportFormat) -> String {
    let mut parts = iso.splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return iso.to_string();
    };
    f.date_pattern
        .replace("yyyy", y)
        .replace("MM", m)
        .replace("dd", d)
}

/// Zeitraum im Kopf: „ab 01.03.2026“ für den Zeitfilter der Liste, ohne ihn „Gesamter Zeitraum“
/// (wie der Mac den ganzen Zeitraum nennt). In der Sprache der Berichtstexte (`f.language`),
/// Englisch mit den Texten der Apple-App („since %@“, „All Time“); das Datum folgt der Region.
pub fn period_label(from_date: &str, f: &PrintReportFormat) -> String {
    let en = f.language == "en";
    match (from_date.is_empty(), en) {
        (true, false) => "Gesamter Zeitraum".to_string(),
        (true, true) => "All Time".to_string(),
        (false, false) => format!("ab {}", day_label(from_date, f)),
        (false, true) => format!("since {}", day_label(from_date, f)),
    }
}

/// Uhrzeit für „Erstellt am … um …“: in den USA `9:05 PM`, sonst `21:05`.
pub fn time_label(hour: i8, minute: i8, locale: &str) -> String {
    if region(locale).is_some_and(|r| r.eq_ignore_ascii_case("US")) {
        let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
        let suffix = if hour < 12 { "AM" } else { "PM" };
        format!("{h12}:{minute:02} {suffix}")
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

/// App-Symbol als `data:`-URL für das Logo im Kopf (dasselbe Bild, das das Fenster zeigt).
pub fn logo_data_url() -> String {
    use base64::Engine as _;
    const ICON: &[u8] = include_bytes!("../../docs/assets/app-icon.png");
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(ICON)
    )
}

/// Schreibt das HTML in eine neue, eindeutig benannte Datei im Temp-Verzeichnis.
/// Unter Unix nur für den Eigentümer lesbar (0600).
pub fn write_temp(html: &str) -> std::io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "girocrab-druck-{}-{nanos}.html",
        std::process::id()
    ));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&path)?;
    f.write_all(html.as_bytes())?;
    Ok(path)
}

/// Erster nicht leerer Wert in Reihenfolge (`LC_ALL` vor `LANG`); leere Variablen gelten als nicht gesetzt.
pub fn first_locale<I: IntoIterator<Item = Option<String>>>(values: I) -> Option<String> {
    values.into_iter().flatten().find(|v| !v.trim().is_empty())
}

/// Wert `name` vom Typ `REG_SZ` aus der Ausgabe von `reg query` (z. B. `LocaleName    REG_SZ    en-US`).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn reg_sz_value(output: &str, name: &str) -> Option<String> {
    output.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        if parts.next()? != name || parts.next()? != "REG_SZ" {
            return None;
        }
        parts.next().map(str::to_string)
    })
}

/// Öffnet die Datei im Standardprogramm für HTML (dem Browser). Kein Win32-Code nötig.
pub fn open_in_browser(path: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    // `status()` wartet auf den kurzen Starter-Prozess (kein Zombie, `clippy::zombie_processes`).
    let status = std::process::Command::new(program).arg(path).status()?;
    // `explorer` meldet auch bei Erfolg oft Exitcode 1: dort zählt nur ein Startfehler.
    if cfg!(windows) || status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "{program} beendet mit {status}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_follows_the_region_in_mm() {
        assert_eq!(Paper::from_locale("en_US.UTF-8"), Paper::Letter);
        assert_eq!(Paper::from_locale("en-CA"), Paper::Letter);
        assert_eq!(Paper::from_locale("fr_CA"), Paper::Letter);
        assert_eq!(Paper::from_locale("fr-CA"), Paper::Letter);
        assert_eq!(Paper::from_locale("es-US"), Paper::Letter);
        assert_eq!(Paper::from_locale("de_DE.UTF-8"), Paper::A4);
        assert_eq!(Paper::from_locale("en_GB@euro"), Paper::A4);
        assert_eq!(Paper::from_locale("C"), Paper::A4);
        assert_eq!(Paper::from_locale(""), Paper::A4);
        assert_eq!(
            (Paper::A4.mm().width_mm, Paper::A4.mm().height_mm),
            (210.0, 297.0)
        );
        assert_eq!(
            (Paper::Letter.mm().width_mm, Paper::Letter.mm().height_mm),
            (215.9, 279.4)
        );
    }

    #[test]
    fn locale_maps_to_the_report_format() {
        assert_eq!(
            format_for_locale("de-DE", "de"),
            PrintReportFormat::german()
        );
        // Unknown regions and an empty locale fall back to German numbers and dates.
        assert_eq!(format_for_locale("", "de"), PrintReportFormat::german());
        assert_eq!(
            format_for_locale("pl-PL", "de"),
            PrintReportFormat::german()
        );
        let us = format_for_locale("en-US", "en");
        assert_eq!(
            (
                us.decimal_separator.as_str(),
                us.grouping_separator.as_str(),
                us.symbol_before,
                us.symbol_separator.as_str(),
                us.date_pattern.as_str(),
                us.language.as_str()
            ),
            (".", ",", true, "", "MM/dd/yyyy", "en")
        );
        assert_eq!(
            format_for_locale("en_GB.UTF-8", "en").date_pattern,
            "dd/MM/yyyy"
        );
        let fr = format_for_locale("fr-FR", "de");
        assert_eq!(
            (fr.decimal_separator.as_str(), fr.symbol_before),
            (",", false)
        );
        // The language of the texts is the core's, whatever the region.
        assert_eq!(format_for_locale("en-US", "de").language, "de");
    }

    #[test]
    fn day_period_and_time_labels() {
        let de = PrintReportFormat::german();
        let us = format_for_locale("en-US", "en");
        assert_eq!(day_label("2026-03-01", &de), "01.03.2026");
        assert_eq!(day_label("2026-03-01", &us), "03/01/2026");
        assert_eq!(day_label("bad", &de), "bad");
        assert_eq!(period_label("2026-03-01", &de), "ab 01.03.2026");
        assert_eq!(period_label("", &de), "Gesamter Zeitraum");
        assert_eq!(period_label("2026-03-01", &us), "since 03/01/2026");
        assert_eq!(period_label("", &us), "All Time");
        // German texts with a US region: German words, US date order.
        let us_de = format_for_locale("en-US", "de");
        assert_eq!(period_label("2026-03-01", &us_de), "ab 03/01/2026");
        assert_eq!(time_label(21, 5, "de-DE"), "21:05");
        assert_eq!(time_label(21, 5, "en-US"), "9:05 PM");
        assert_eq!(time_label(0, 30, "en_US.UTF-8"), "12:30 AM");
        assert!(logo_data_url().starts_with("data:image/png;base64,iVBOR"));
    }

    #[test]
    fn locale_skips_empty_values_and_reads_registry_output() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(first_locale([s(""), s("fr_CA.UTF-8")]), s("fr_CA.UTF-8"));
        assert_eq!(first_locale([s("en_US"), s("de_DE")]), s("en_US"));
        assert_eq!(first_locale([None, s("  ")]), None);
        let out = "\r\nHKEY_CURRENT_USER\\Control Panel\\International\r\n    LocaleName    REG_SZ    en-US\r\n\r\n";
        assert_eq!(reg_sz_value(out, "LocaleName"), s("en-US"));
        assert_eq!(reg_sz_value(out, "sCountry"), None);
        assert_eq!(reg_sz_value("", "LocaleName"), None);
    }

    #[test]
    fn temp_file() {
        let p = write_temp("<html></html>").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "<html></html>");
        let _ = std::fs::remove_file(p);
    }
}
