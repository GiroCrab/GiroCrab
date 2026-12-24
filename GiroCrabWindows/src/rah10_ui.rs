//! RAH-10 setup in "Bank hinzufügen": pick a Commerzbank keyfile, check it locally and hand its
//! content to `Vault::add_rah10_connection` (Mac: `Rah10AddForm`, `Rah10KeyfileReader`).
//! Only the path is kept between picking and adding; the content is never shown or logged,
//! and log lines pass through `sanitize_report_text` with path and file name as known terms.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use girocrab_core::Vault;

/// Same bound as the core (`KeyFile::open`) and the Mac reader.
pub const MAX_KEYFILE_SIZE: u64 = 4 * 1024 * 1024;
const DISPLAY_NAME: &str = "Commerzbank";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyfileError {
    NoFile,
    NotRegular,
    Empty,
    TooLarge,
    NotKeyfile,
    Unreadable,
    NoPassword,
}

impl KeyfileError {
    pub fn user_text(self) -> &'static str {
        match self {
            Self::NoFile => "Bitte zuerst die Schlüsseldatei auswählen.",
            Self::NotRegular => {
                "Bitte eine reguläre Schlüsseldatei auswählen. Verknüpfungen und Sonderdateien werden nicht unterstützt."
            }
            Self::Empty => "Die Datei ist leer.",
            Self::TooLarge => "Die Datei ist größer als 4 MiB.",
            Self::NotKeyfile => "Die Datei ist keine Schlüsseldatei (RAH-10).",
            Self::Unreadable => "Die Schlüsseldatei konnte nicht gelesen werden.",
            Self::NoPassword => "Bitte das Passwort der Schlüsseldatei eingeben.",
        }
    }
}

/// Start of the core message when the file lacks the bank's public keys. The core points to a
/// setup dialog that fetches and confirms them; this one has no such step yet.
const MISSING_BANK_KEYS: &str = "Öffentliche Bankschlüssel fehlen";

const MISSING_BANK_KEYS_TEXT: &str = "Diese Schlüsseldatei enthält die öffentlichen Bankschlüssel nicht. Das Abrufen und Bestätigen der Bankschlüssel gibt es in der Windows-App noch nicht; die Einrichtung ist dafür derzeit nur in der Mac-App möglich.";

/// Core error (already German) as the visible dialog text.
pub fn core_error_text(core: &str) -> String {
    match core.trim() {
        "" => "Die Schlüsseldatei konnte nicht übernommen werden. Bitte Datei und Passwort prüfen."
            .into(),
        msg if msg.starts_with(MISSING_BANK_KEYS) => MISSING_BANK_KEYS_TEXT.into(),
        msg => format!("Die Schlüsseldatei konnte nicht übernommen werden: {msg}"),
    }
}

pub fn check_size(len: u64) -> Result<(), KeyfileError> {
    match len {
        0 => Err(KeyfileError::Empty),
        n if n > MAX_KEYFILE_SIZE => Err(KeyfileError::TooLarge),
        _ => Ok(()),
    }
}

/// Local pre-check only (text, PDF, ZIP); header, version and MAC are checked by the core.
pub fn validate_keyfile(bytes: &[u8]) -> Result<(), KeyfileError> {
    check_size(bytes.len() as u64)?;
    let text = std::str::from_utf8(bytes)
        .is_ok_and(|s| s.chars().all(|c| c.is_whitespace() || !c.is_control()));
    if text || bytes.starts_with(b"%PDF") || bytes.starts_with(b"PK\x03\x04") {
        return Err(KeyfileError::NotKeyfile);
    }
    Ok(())
}

/// Reads a bounded regular file without following a final symlink.
pub fn read_keyfile(path: &Path) -> Result<Vec<u8>, KeyfileError> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| KeyfileError::Unreadable)?;
    if !meta.file_type().is_file() {
        return Err(KeyfileError::NotRegular);
    }
    check_size(meta.len())?;
    let file = std::fs::File::open(path).map_err(|_| KeyfileError::Unreadable)?;
    // Check the opened handle again: the path may have been swapped in between.
    let meta = file.metadata().map_err(|_| KeyfileError::Unreadable)?;
    if !meta.is_file() {
        return Err(KeyfileError::NotRegular);
    }
    check_size(meta.len())?;
    let mut bytes = Vec::new();
    file.take(MAX_KEYFILE_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| KeyfileError::Unreadable)?;
    validate_keyfile(&bytes)?;
    Ok(bytes)
}

fn size_label(len: u64) -> String {
    format!("Schlüsseldatei ausgewählt ({} KB)", len.div_ceil(1024))
}

struct Selection {
    generation: u64,
    /// Counts the picks that reached `select`; only the newest one may store its path.
    pick: u64,
    path: Option<PathBuf>,
}

impl Selection {
    const fn new() -> Self {
        Self {
            generation: 0,
            pick: 0,
            path: None,
        }
    }

    fn begin_pick(&mut self) -> u64 {
        self.pick += 1;
        self.pick
    }

    /// Stores the outcome of a pick unless a reset or a newer pick overtook it (`None`).
    fn finish_pick(
        &mut self,
        path: &Path,
        generation: u64,
        pick: u64,
        checked: Result<u64, KeyfileError>,
    ) -> Option<Result<String, KeyfileError>> {
        if self.generation != generation || self.pick != pick {
            return None;
        }
        Some(match checked {
            Ok(len) => {
                self.path = Some(path.to_path_buf());
                Ok(size_label(len))
            }
            Err(e) => {
                self.path = None;
                Err(e)
            }
        })
    }

    fn forget(&mut self) {
        self.generation += 1;
        self.path = None;
    }

    /// Forgets the file only while the selection is still the one the caller started with.
    fn forget_if(&mut self, generation: u64) {
        if self.generation == generation {
            self.forget();
        }
    }
}

static SELECTION: Mutex<Selection> = Mutex::new(Selection::new());

pub fn generation() -> u64 {
    SELECTION.lock().unwrap().generation
}

/// Dialog opened, setup done: forget the file and discard picks still in flight.
pub fn forget_selection() {
    SELECTION.lock().unwrap().forget();
}

/// Checks the picked file and remembers its path. `Ok(None)`: a reset or a newer pick
/// overtook this one.
pub fn select(path: PathBuf, generation: u64) -> Result<Option<String>, String> {
    let pick = SELECTION.lock().unwrap().begin_pick();
    let checked = read_keyfile(&path).map(|b| b.len() as u64);
    let outcome = SELECTION
        .lock()
        .unwrap()
        .finish_pick(&path, generation, pick, checked);
    match outcome {
        None => Ok(None),
        Some(Ok(label)) => Ok(Some(label)),
        Some(Err(e)) => {
            log_failure(&path, e.user_text());
            Err(e.user_text().into())
        }
    }
}

/// Worker thread: reads the chosen file again and hands its content to the core.
pub fn add(vault: &Vault, password: String) -> Result<String, String> {
    if password.is_empty() {
        return Err(KeyfileError::NoPassword.user_text().into());
    }
    let (path, generation) = {
        let s = SELECTION.lock().unwrap();
        (s.path.clone(), s.generation)
    };
    let path = path.ok_or_else(|| KeyfileError::NoFile.user_text().to_string())?;
    let bytes = read_keyfile(&path).map_err(|e| {
        log_failure(&path, e.user_text());
        e.user_text().to_string()
    })?;
    match vault.add_rah10_connection(bytes, password, DISPLAY_NAME.into()) {
        Ok(_) => {
            // A lock/unlock meanwhile may have started a newer selection: leave that one alone.
            SELECTION.lock().unwrap().forget_if(generation);
            Ok(format!(
                "{DISPLAY_NAME} (Schlüsseldatei) hinzugefügt. Mit „Jetzt abrufen“ starten Sie den ersten Abruf."
            ))
        }
        Err(e) => {
            let msg = core_error_text(&e.to_string());
            log_failure(&path, &msg);
            Err(msg)
        }
    }
}

fn log_failure(path: &Path, msg: &str) {
    let mut terms = vec![path.display().to_string()];
    if let Some(name) = path.file_name() {
        terms.push(name.to_string_lossy().into_owned());
    }
    let line = format!("RAH-10-Einrichtung ({}): {msg}", path.display());
    // `eprintln!` panics when stderr is closed or redirected to a failing sink, which would
    // end the worker before it clears the busy state; `diag` writes best-effort.
    crate::diag::warn(
        "rah10-setup",
        &girocrab_core::report_sanitizer::sanitize_report_text(line, terms),
    );
}

/// Dialog text when the add worker ran into the guard (`cause` from `run_guarded_traced`).
pub fn guard_error_text(cause: &str, timeout_secs: u64) -> String {
    if cause.starts_with("timeout") {
        format!(
            "Zeitüberschreitung: Das Hinzufügen der Schlüsseldatei kam nach {timeout_secs} Sekunden nicht zurück. Der Vorgang kann im Hintergrund noch abschließen — bitte in der Liste nachsehen, ob der Zugang angelegt wurde, bevor du es erneut versuchst."
        )
    } else {
        "Interner Fehler beim Hinzufügen der Schlüsseldatei. Bitte in der Liste nachsehen, ob der Zugang angelegt wurde, und den Fehler über „Problem melden“ schicken.".into()
    }
}

/// Native file dialog (Windows). Elsewhere (development builds) `GIROCRAB_RAH10_KEYFILE`.
#[cfg(windows)]
pub fn pick_keyfile() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Schlüsseldatei (RAH-10) auswählen")
        .pick_file()
}

#[cfg(not(windows))]
pub fn pick_keyfile() -> Option<PathBuf> {
    std::env::var_os("GIROCRAB_RAH10_KEYFILE").map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("girocrab-rah10-{}-{name}", std::process::id()))
    }

    fn binary() -> Vec<u8> {
        (0..=255u8).cycle().take(2048).collect()
    }

    #[test]
    fn size_limits() {
        assert_eq!(check_size(0), Err(KeyfileError::Empty));
        assert_eq!(check_size(MAX_KEYFILE_SIZE), Ok(()));
        assert_eq!(
            check_size(MAX_KEYFILE_SIZE + 1),
            Err(KeyfileError::TooLarge)
        );
        assert_eq!(validate_keyfile(&[]), Err(KeyfileError::Empty));
    }

    #[test]
    fn format_detection() {
        assert_eq!(validate_keyfile(&binary()), Ok(()));
        let csv = b"Datum;Betrag\n2026-01-01;1,00\n";
        assert_eq!(validate_keyfile(csv), Err(KeyfileError::NotKeyfile));
        assert_eq!(
            validate_keyfile(b"%PDF-1.7\x00\xff"),
            Err(KeyfileError::NotKeyfile)
        );
        assert_eq!(
            validate_keyfile(b"PK\x03\x04\x00\xff"),
            Err(KeyfileError::NotKeyfile)
        );
    }

    #[test]
    fn reads_only_regular_non_empty_files() {
        let (empty, ok) = (temp_path("empty"), temp_path("ok"));
        std::fs::write(&empty, []).unwrap();
        std::fs::write(&ok, binary()).unwrap();
        assert_eq!(read_keyfile(&empty), Err(KeyfileError::Empty));
        assert_eq!(read_keyfile(&ok).map(|b| b.len()), Ok(2048));
        assert_eq!(
            read_keyfile(&std::env::temp_dir()),
            Err(KeyfileError::NotRegular)
        );
        assert_eq!(
            read_keyfile(&temp_path("missing")),
            Err(KeyfileError::Unreadable)
        );
        #[cfg(unix)]
        {
            let link = temp_path("link");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(&ok, &link).unwrap();
            assert_eq!(read_keyfile(&link), Err(KeyfileError::NotRegular));
            let _ = std::fs::remove_file(&link);
        }
        for p in [empty, ok] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn errors_map_to_distinct_user_texts() {
        use KeyfileError::*;
        let all = [
            NoFile, NotRegular, Empty, TooLarge, NotKeyfile, Unreadable, NoPassword,
        ];
        let texts: HashSet<_> = all.iter().map(|e| e.user_text()).collect();
        assert_eq!(texts.len(), all.len());
        assert!(texts.iter().all(|t| !t.is_empty() && t.ends_with('.')));
        assert!(core_error_text("  ").contains("Passwort prüfen"));
        let msg =
            core_error_text("Die Schlüsseldatei enthält keinen unterstützten Commerzbank-Zugang.");
        assert!(msg.ends_with("keinen unterstützten Commerzbank-Zugang."));
    }

    fn pick(sel: &mut Selection, name: &str, len: u64) -> Option<Result<String, KeyfileError>> {
        let generation = sel.generation;
        let n = sel.begin_pick();
        sel.finish_pick(Path::new(name), generation, n, Ok(len))
    }

    #[test]
    fn an_older_pick_finishing_late_does_not_replace_the_newer_one() {
        let mut sel = Selection::new();
        let generation = sel.generation;
        let first = sel.begin_pick();
        let second = sel.begin_pick();
        // the newer pick reads fast and finishes first
        assert!(
            sel.finish_pick(Path::new("zwei.key"), generation, second, Ok(2048))
                .is_some()
        );
        // the slow read of the older pick must neither store its path nor report a label
        assert!(
            sel.finish_pick(Path::new("eins.key"), generation, first, Ok(1024))
                .is_none()
        );
        assert_eq!(sel.path.as_deref(), Some(Path::new("zwei.key")));
    }

    #[test]
    fn a_failing_older_pick_does_not_clear_the_newer_selection() {
        let mut sel = Selection::new();
        let generation = sel.generation;
        let first = sel.begin_pick();
        pick(&mut sel, "neu.key", 2048).unwrap().unwrap();
        assert!(
            sel.finish_pick(
                Path::new("alt.key"),
                generation,
                first,
                Err(KeyfileError::Unreadable)
            )
            .is_none()
        );
        assert_eq!(sel.path.as_deref(), Some(Path::new("neu.key")));
    }

    #[test]
    fn a_pick_started_before_a_reset_is_dropped() {
        let mut sel = Selection::new();
        let generation = sel.generation;
        let n = sel.begin_pick();
        sel.forget();
        assert!(
            sel.finish_pick(Path::new("alt.key"), generation, n, Ok(1024))
                .is_none()
        );
        assert_eq!(sel.path, None);
    }

    #[test]
    fn finishing_an_add_keeps_a_selection_made_after_a_lock() {
        let mut sel = Selection::new();
        pick(&mut sel, "a.key", 1024).unwrap().unwrap();
        let add_generation = sel.generation;
        // lock and unlock while the add runs, then the user picks file B in the new dialog
        sel.forget();
        pick(&mut sel, "b.key", 1024).unwrap().unwrap();
        sel.forget_if(add_generation);
        assert_eq!(sel.path.as_deref(), Some(Path::new("b.key")));
        // an add that still owns the selection does clear it
        let own = sel.generation;
        sel.forget_if(own);
        assert_eq!(sel.path, None);
    }

    #[test]
    fn missing_bank_keys_get_an_honest_text_without_the_setup_dialog() {
        let core = "Öffentliche Bankschlüssel fehlen. Bitte im Einrichtungsdialog die Bankschlüssel abrufen und ihre Prüfwerte unabhängig mit der Commerzbank-Quelle vergleichen.";
        let text = core_error_text(core);
        assert!(text.contains("Windows-App noch nicht"));
        assert!(!text.contains("Einrichtungsdialog"));
    }

    #[test]
    fn guard_texts_name_the_key_file_not_a_bank() {
        let timeout = guard_error_text("timeout still_running=true", 30);
        assert!(timeout.contains("Schlüsseldatei") && timeout.contains("30 Sekunden"));
        let panic = guard_error_text("panic", 30);
        assert!(panic.contains("Schlüsseldatei") && !panic.contains("Bank"));
    }
}
