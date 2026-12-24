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

/// Core error (already German) as the visible dialog text.
pub fn core_error_text(core: &str) -> String {
    match core.trim() {
        "" => "Die Schlüsseldatei konnte nicht übernommen werden. Bitte Datei und Passwort prüfen."
            .into(),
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
    path: Option<PathBuf>,
}

static SELECTION: Mutex<Selection> = Mutex::new(Selection {
    generation: 0,
    path: None,
});

pub fn generation() -> u64 {
    SELECTION.lock().unwrap().generation
}

/// Dialog opened, setup done: forget the file and discard picks still in flight.
pub fn forget_selection() {
    let mut s = SELECTION.lock().unwrap();
    s.generation += 1;
    s.path = None;
}

/// Checks the picked file and remembers its path. `Ok(None)`: reset happened meanwhile.
pub fn select(path: PathBuf, generation: u64) -> Result<Option<String>, String> {
    let checked = read_keyfile(&path).map(|b| b.len() as u64);
    let mut s = SELECTION.lock().unwrap();
    if s.generation != generation {
        return Ok(None);
    }
    match checked {
        Ok(len) => {
            s.path = Some(path);
            Ok(Some(size_label(len)))
        }
        Err(e) => {
            s.path = None;
            drop(s);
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
    let path = SELECTION.lock().unwrap().path.clone();
    let path = path.ok_or_else(|| KeyfileError::NoFile.user_text().to_string())?;
    let bytes = read_keyfile(&path).map_err(|e| {
        log_failure(&path, e.user_text());
        e.user_text().to_string()
    })?;
    match vault.add_rah10_connection(bytes, password, DISPLAY_NAME.into()) {
        Ok(_) => {
            forget_selection();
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
    eprintln!(
        "{}",
        girocrab_core::report_sanitizer::sanitize_report_text(line, terms)
    );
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
}
