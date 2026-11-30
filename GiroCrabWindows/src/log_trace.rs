//! Ablaufspur für das Protokoll (#2070): eine Laufnummer je Vorgang (`bank-add#7`, `sync#3`) und die
//! Dauer seit dessen Start in jeder Zeile. So zeigt ein Bericht, welcher Versuch wo stehen blieb und ob
//! er hing oder nur langsam war — ohne Bankname, BLZ oder Login.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// Ein Vorgang im Protokoll; seine Kategorie trägt die Laufnummer.
#[derive(Clone)]
pub struct Attempt {
    category: String,
    started: Instant,
}

impl Attempt {
    pub fn start(kind: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Self {
            category: format!("{kind}#{n}"),
            started: Instant::now(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn info(&self, step: &str) {
        crate::diag::info(&self.category, &self.line(step));
    }

    pub fn warn(&self, step: &str) {
        crate::diag::warn(&self.category, &self.line(step));
    }

    fn line(&self, step: &str) -> String {
        format!("{step} elapsed_ms={}", self.elapsed().as_millis())
    }
}

/// Schlusszeile eines Vorgangs. Bei Erfolg ohne die Meldung (sie nennt die Bank); bei einem Fehler
/// der Grund (`cause`) oder der Text, den der Dialog zeigt — `diag` bereinigt ihn mit den bekannten
/// Begriffen.
pub fn done_line<T>(result: &Result<T, String>, cause: Option<&str>) -> String {
    match (result, cause) {
        (Ok(_), _) => "step=done ok".into(),
        (Err(_), Some(cause)) => format!("step=done err={cause}"),
        (Err(e), None) => format!("step=done err={e}"),
    }
}

/// Grund eines über `run_guarded` abgesicherten Vorgangs, erkannt am tatsächlichen Ausgang des
/// Wächters: an der Meldung, die nur sein Panic- bzw. Zeitüberschreitungszweig erzeugt. Nie an
/// der Dauer, damit ein gewöhnlicher Fehler seinen Text in der Schlusszeile behält.
pub fn guard_cause<T>(
    result: &Result<T, String>,
    panic_msg: &str,
    timeout_msg: &str,
) -> Option<&'static str> {
    match result {
        Err(e) if e == panic_msg => Some("panic"),
        Err(e) if e == timeout_msg => Some("timeout still_running=true"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_cause_comes_from_the_guard_not_the_clock() {
        use std::time::Duration;
        let short = Duration::from_millis(20);
        let timeout_msg = crate::guard_timeout_msg(short);
        let late: Result<(), String> = crate::run_guarded(short, || {
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        });
        assert_eq!(
            guard_cause(&late, crate::ADD_PANIC_MSG, &timeout_msg),
            Some("timeout still_running=true")
        );

        let long = Duration::from_secs(5);
        let long_msg = crate::guard_timeout_msg(long);
        let panicked: Result<(), String> =
            crate::run_guarded(long, || -> Result<(), String> { panic!("boom") });
        assert_eq!(
            guard_cause(&panicked, crate::ADD_PANIC_MSG, &long_msg),
            Some("panic")
        );

        // Ein gewöhnlicher Fehler bleibt einer, auch wenn die Frist schon verstrichen wäre:
        // seine Meldung landet unverändert in der Schlusszeile.
        let ordinary: Result<(), String> =
            crate::run_guarded(long, || Err("Bank abgelehnt".into()));
        let cause = guard_cause(&ordinary, crate::ADD_PANIC_MSG, &timeout_msg);
        assert_eq!(cause, None);
        assert_eq!(done_line(&ordinary, cause), "step=done err=Bank abgelehnt");
    }

    #[test]
    fn attempts_get_their_own_running_number() {
        let a = Attempt::start("bank-add");
        let b = Attempt::start("bank-add");
        let n = |x: &Attempt| {
            x.category
                .strip_prefix("bank-add#")
                .and_then(|n| n.parse::<u64>().ok())
                .expect("bank-add#<n>")
        };
        assert!(n(&b) > n(&a));
    }

    #[test]
    fn every_line_carries_the_elapsed_time() {
        let a = Attempt::start("sync");
        let line = a.line("step=poll poll=3 interval_s=5");
        assert!(line.starts_with("step=poll poll=3 interval_s=5 elapsed_ms="));
    }

    #[test]
    fn done_line_names_the_outcome_but_not_the_success_text() {
        let ok: Result<String, String> = Ok("Testbank hinzugefügt.".into());
        assert_eq!(done_line(&ok, None), "step=done ok");
        let err: Result<String, String> = Err("Login abgelehnt".into());
        assert_eq!(done_line(&err, None), "step=done err=Login abgelehnt");
        assert_eq!(done_line(&err, Some("panic")), "step=done err=panic");
        assert_eq!(
            done_line(&err, Some("timeout still_running=true")),
            "step=done err=timeout still_running=true"
        );
    }

    #[test]
    fn dropped_lines_are_reported_on_the_next_line() {
        assert_eq!(crate::diag::with_dropped("a".into(), 0), "a");
        assert_eq!(crate::diag::with_dropped("a".into(), 3), "a dropped=3");
    }
}
