//! Protokoll des Windows-Clients, in der Form, die der macOS-Client mit `os.Logger` benutzt:
//! **Kategorie** je Bereich, **Stufe** je Zeile, Werte standardmäßig maskiert, und die Zeilen
//! verlassen das Programm (Konsole und Datei).
//!
//! macOS schreibt über `Logger(subsystem: "net.24unix.girocrab", category: "enablebanking-key")`
//! in das einheitliche Systemprotokoll und gibt nur einzeln geprüfte Werte mit `privacy: .public`
//! frei. Windows hat kein solches Sammelprotokoll; der nächste Weg ist die eigene Zeile auf stderr
//! und in `girocrab.log` neben dem Tresor — mit denselben Regeln: Kategorie, Stufe, maskiert.
//!
//! Stufenfilter: `GIROCRAB_LOG=error|warn|info|debug` (Standard `info`).
//!
//! Konsole und Datei bedient ein eigener Faden; `error`/`warn`/`info`/`debug` legen die Zeile nur
//! in dessen Warteschlange und kehren sofort zurück. Eine stockende Platte hält damit weder die
//! Oberfläche noch einen Arbeitsfaden an.
//!
//! Der Client ist ein Konsolen-Programm (`PE Subsystem 3`), deshalb fängt
//! `girocrab.exe 2>&1 | Tee-Object -FilePath …` jede Zeile mit. Ein Start über eine Verknüpfung
//! zeigt kein stderr — dafür ist die Datei da. Ein Panic in einem Arbeitsfaden hätte sonst gar
//! keine Spur: der Dialog bleibt auf „Bank wird eingerichtet …“ stehen.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{OnceLock, RwLock};

use girocrab_core::report_sanitizer::sanitize_report_text;

static LOG: OnceLock<Log> = OnceLock::new();
/// Zeilen gehen über diesen Kanal an einen eigenen Faden. Kein Aufrufer wartet auf die Platte:
/// eine stockende Datei oder Konsole darf die Oberfläche nicht anhalten (#2032 review).
static WRITER: OnceLock<SyncSender<String>> = OnceLock::new();
/// Obergrenze des Kanals. Ist er voll, fällt die Zeile weg — ein Protokoll, das den Speicher
/// volllaufen lässt, wäre der schlechtere Tausch.
const WRITER_QUEUE: usize = 1024;
/// Was maskiert wird, sobald der Tresor offen ist (Kontonamen, Inhaber, IBANs, Kennungen).
static TERMS: RwLock<Vec<String>> = RwLock::new(Vec::new());
static THRESHOLD: OnceLock<Level> = OnceLock::new();

/// Stufe einer Zeile, aufsteigend gesprochen.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
        }
    }

    fn from_name(name: &str) -> Option<Level> {
        match name.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Level::Error),
            "warn" | "warning" => Some(Level::Warn),
            "info" => Some(Level::Info),
            "debug" => Some(Level::Debug),
            _ => None,
        }
    }
}

/// Schreibt Zeilen mit UTC-Zeitstempel an eine feste Datei.
pub struct Log {
    path: PathBuf,
}

impl Log {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Self { path }
    }

    /// Hängt eine fertige Zeile an. Schreibfehler werden geschluckt: das Protokoll darf nie der
    /// Grund sein, dass die App stehen bleibt.
    pub fn write_line(&self, line: &str) {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(file, "{line}");
        }
    }

    /// Panics landen in der Datei statt nur auf einem stderr, das ein Fensterstart nicht zeigt.
    pub fn install_panic_hook(&self) {
        let path = self.path.clone();
        std::panic::set_hook(Box::new(move |info| {
            // Dieselbe Maskierung wie jede andere Zeile: eine Panic-Meldung kann Werte aus dem
            // Aufruf tragen, und die Datei geht an Fehlerberichte (#2032 review).
            let text = sanitized(&panic_line(info), &known_terms());
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                let _ = writeln!(file, "{text}");
            }
            // Zusätzlich auf stderr, falls jemand mit Konsole gestartet hat.
            stderr_best_effort(&text);
        }));
    }
}

/// Ab dieser Größe wird das Protokoll beim Start beiseitegelegt. Ohne Grenze wächst die Datei
/// mit jeder Sitzung, und ein Fehlerbericht hängt Megabytes alter Läufe an.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// Verschiebt `path` nach `<path>.1`, wenn die Datei größer als `limit` ist. Eine Vorgängerdatei,
/// die ältere wird ersetzt. Fehler werden geschluckt wie beim Schreiben.
fn rotate_if_large(path: &Path, limit: u64) {
    let too_big = std::fs::metadata(path)
        .map(|m| m.len() > limit)
        .unwrap_or(false);
    if too_big {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        let _ = std::fs::rename(path, PathBuf::from(old));
    }
}

/// Richtet das Protokoll einmalig ein (erster Aufruf gewinnt). Den Panic-Hook setzt `main` selbst:
/// Er gilt für den ganzen Prozess, und in den Tests zöge sonst jeder Panic eines anderen Tests
/// einen vollständigen Backtrace nach sich (unter Windows langsam, Zeitgrenzen reißen).
pub fn init(path: impl Into<PathBuf>) -> &'static Log {
    LOG.get_or_init(|| {
        let path = path.into();
        rotate_if_large(&path, MAX_LOG_BYTES);
        let log = Log::new(path.clone());
        let (tx, rx) = sync_channel::<String>(WRITER_QUEUE);
        let sink = Log::new(path);
        std::thread::spawn(move || {
            while let Ok(line) = rx.recv() {
                // Konsole zuerst: sie ist der Weg, der auch ohne Datei sofort etwas zeigt.
                stderr_best_effort(&line);
                sink.write_line(&line);
            }
        });
        let _ = WRITER.set(tx);
        log
    })
}

/// Die gesetzten Begriffe, kopiert: das Schreiben hält den Lock nicht.
fn known_terms() -> Vec<String> {
    TERMS.read().map(|t| t.clone()).unwrap_or_default()
}

/// stderr ohne Panic. `eprintln!` panict, wenn der Schreibvorgang scheitert — eine umgeleitete
/// Konsole, die mitten im Lauf zumacht, würde damit den Protokollfaden (und über den Hook den
/// Prozess) beenden. Die Datei bekommt die Zeile trotzdem.
fn stderr_best_effort(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

/// Setzt die Begriffe, die auf Konsole und in der Datei maskiert werden. Aufruf bei jedem
/// Anzeigen des entsperrten Tresors, damit neue Konten und Gegenparteien dazukommen; vor dem
/// ersten Entsperren wird unverändert geschrieben, weil es dann nichts zu verbergen gibt.
pub fn set_known_terms(terms: Vec<String>) {
    if let Ok(mut current) = TERMS.write() {
        *current = terms;
    }
}

/// Schwelle aus `GIROCRAB_LOG`, sonst `info`.
fn threshold() -> Level {
    *THRESHOLD.get_or_init(|| {
        std::env::var("GIROCRAB_LOG")
            .ok()
            .as_deref()
            .and_then(Level::from_name)
            .unwrap_or(Level::Info)
    })
}

pub fn warn(category: &str, message: &str) {
    emit(Level::Warn, category, message);
}

pub fn info(category: &str, message: &str) {
    emit(Level::Info, category, message);
}

/// Zeilen, die bei vollem Kanal weggefallen sind (#2070); die nächste geschriebene Zeile nennt die Zahl.
static DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Hängt `dropped=N` an, wenn seit der letzten geschriebenen Zeile welche weggefallen sind.
pub(crate) fn with_dropped(text: String, dropped: u64) -> String {
    if dropped == 0 {
        text
    } else {
        format!("{text} dropped={dropped}")
    }
}

fn emit(level: Level, category: &str, message: &str) {
    if level > threshold() {
        return;
    }
    let text = format_line(level, category, message, &known_terms());
    match WRITER.get() {
        // Voll oder Faden weg: die Zeile fällt weg, der Aufrufer läuft weiter; gezählt wird sie.
        Some(tx) => {
            let dropped = DROPPED.swap(0, std::sync::atomic::Ordering::Relaxed);
            if tx.try_send(with_dropped(text, dropped)).is_err() {
                DROPPED.fetch_add(dropped + 1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        // Vor `init` gibt es keine Datei; dann bleibt die Konsole.
        None => stderr_best_effort(&text),
    }
}

/// Eine Zeile im Zuschnitt des einheitlichen Protokolls: Zeit, Stufe, Kategorie, Meldung —
/// die Meldung vorher bereinigt.
fn format_line(level: Level, category: &str, message: &str, terms: &[String]) -> String {
    let message = sanitized(message, terms);
    format!("{} {:<5} {}: {message}", stamp(), level.name(), category)
}

/// Bereinigt eine Zeile mit den bekannten Begriffen. Ohne Begriffe bleibt sie unverändert.
fn sanitized(line: &str, terms: &[String]) -> String {
    if terms.is_empty() {
        return line.to_string();
    }
    sanitize_report_text(line.to_string(), terms.to_vec())
}

/// Zeile für einen Panic. Die Meldung wird gekürzt, weil sie mitunter Werte aus dem Aufruf trägt.
fn panic_line(info: &std::panic::PanicHookInfo<'_>) -> String {
    let location = info
        .location()
        .map(|l| format!("{}:{}", l.file(), l.line()))
        .unwrap_or_else(|| "unbekannt".to_string());
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_default();
    let message: String = message.chars().take(300).collect();
    let backtrace = std::backtrace::Backtrace::force_capture();
    format!(
        "{} PANIC  panic: {location}: {message}\n{backtrace}",
        stamp()
    )
}

/// `JJJJ-MM-TT hh:mm:ss.mmm` aus der Systemzeit, ohne zusätzliche Abhängigkeit.
fn stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let (days, rest) = (now.as_secs() / 86_400, now.as_secs() % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600,
        (rest / 60) % 60,
        rest % 60,
        now.subsec_millis()
    )
}

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag). Nach Hinnant, `civil_from_days`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_date_conversion_matches_known_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
    }

    #[test]
    fn a_line_carries_time_level_and_category() {
        let line = format_line(Level::Info, "bank-add", "choice=0 demo", &[]);
        assert!(line.contains(" INFO  bank-add: choice=0 demo"), "{line}");
        assert!(line.starts_with("20") && line.contains('Z'), "{line}");
    }

    #[test]
    fn known_terms_are_masked_before_the_line_leaves_the_process() {
        let line = "bank_add: Konto Girokonto, IBAN DE02120300000000202051, Login 1234";
        let clean = format_line(
            Level::Info,
            "bank-add",
            line,
            &[
                "Girokonto".into(),
                "DE02120300000000202051".into(),
                "1234".into(),
            ],
        );
        assert!(!clean.contains("Girokonto"), "unerwartet: {clean}");
        assert!(
            !clean.contains("DE02120300000000202051"),
            "unerwartet: {clean}"
        );
        assert!(clean.contains("bank_add"), "Kontext muss bleiben: {clean}");
    }

    #[test]
    fn without_known_terms_a_line_passes_unchanged() {
        // Die Meldung wird verglichen, der Zeitstempel nicht: zwei Aufrufe von `stamp()` können
        // in verschiedene Millisekunden fallen (auf dem Windows-Läufer passiert), und dann
        // entscheidet die Uhr über den Test statt die Weitergabe der Zeile.
        let line = format_line(Level::Info, "bank-add", "choice=0 demo", &[]);
        let mut parts = line.splitn(3, ' ');
        let date = parts.next().unwrap_or_default();
        let clock = parts.next().unwrap_or_default();
        let rest = parts.next().unwrap_or_default();
        assert!(
            date.starts_with("20") && clock.ends_with('Z'),
            "Zeitstempel fehlt: {line}"
        );
        assert_eq!(rest, "INFO  bank-add: choice=0 demo");
    }

    /// Der Panic-Hook geht durch dieselbe Bereinigung wie jede andere Zeile — Meldung und
    /// Backtrace. Geprüft wird die reine Funktion, weil `TERMS` global ist und ein Test, der es
    /// setzt, die anderen Tests desselben Prozesses mitverändert.
    #[test]
    fn a_panic_text_is_masked_like_a_log_line() {
        let text = "2026-11-28 21:41:00.000Z PANIC  panic: src\\main.rs:12: Konto Girokonto, Signatur DE02120300000000202051\n   0: std::panicking::begin_panic";
        let masked = sanitized(text, &["Girokonto".into(), "DE02120300000000202051".into()]);
        assert!(!masked.contains("Girokonto"), "unerwartet: {masked}");
        assert!(
            !masked.contains("DE02120300000000202051"),
            "unerwartet: {masked}"
        );
        assert!(
            masked.contains("PANIC") && masked.contains("begin_panic"),
            "Kontext muss bleiben: {masked}"
        );
    }

    #[test]
    fn levels_order_from_error_to_debug_and_read_from_the_environment() {
        assert!(
            Level::Error < Level::Warn && Level::Warn < Level::Info && Level::Info < Level::Debug
        );
        assert_eq!(Level::from_name("debug"), Some(Level::Debug));
        assert_eq!(Level::from_name(" WARN "), Some(Level::Warn));
        assert_eq!(Level::from_name("laut"), None);
        // Standard ist info: debug fällt raus, error bleibt.
        assert!(Level::Debug > Level::Info && Level::Error <= Level::Info);
    }

    /// Der Weg der Zeile: Aufruf, Warteschlange, eigener Faden, Datei.
    #[test]
    fn a_line_reaches_the_file_through_the_writer_thread() {
        let path = crate::test_tmp::path("diag-writer.log");
        init(path.clone());
        // `init` setzt keinen Panic-Hook: ein Panic eines Tests landet nicht im Protokoll.
        let _ = std::panic::catch_unwind(|| panic!("kein Hook"));
        info("bank-add", "worker start");
        let mut seen = String::new();
        for _ in 0..100 {
            seen = std::fs::read_to_string(&path).unwrap_or_default();
            if seen.contains("worker start") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = std::fs::remove_file(&path);
        assert!(
            seen.contains("INFO  bank-add: worker start"),
            "unerwartet: {seen}"
        );
        assert!(!seen.contains("PANIC"), "unerwartet: {seen}");
    }

    #[test]
    fn a_line_lands_in_the_file_with_a_timestamp() {
        let path = std::env::temp_dir().join(format!(
            "girocrab-diag-{}-{}.log",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let log = Log::new(&path);
        log.write_line(&format_line(Level::Info, "bank-add", "worker start", &[]));
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(
            text.contains("bank-add: worker start"),
            "unerwartet: {text}"
        );
        assert!(
            text.starts_with("20") && text.contains(" INFO "),
            "Zeitstempel oder Stufe fehlt: {text}"
        );
    }

    /// Über der Grenze wandert das Protokoll nach `.1`, darunter bleibt es, wo es ist.
    #[test]
    fn a_log_over_the_limit_moves_aside_at_start() {
        let dir = std::env::temp_dir().join(format!(
            "girocrab-diag-rotate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("girocrab.log");
        std::fs::write(&path, "x".repeat(64)).unwrap();

        rotate_if_large(&path, 1024);
        let kept = path.exists();

        rotate_if_large(&path, 16);
        let moved = !path.exists();
        let old = std::fs::read_to_string(dir.join("girocrab.log.1")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);

        assert!(kept, "unter der Grenze bleibt die Datei");
        assert!(moved, "über der Grenze wird sie verschoben");
        assert_eq!(old.len(), 64, "der Inhalt liegt in girocrab.log.1");
    }
}
