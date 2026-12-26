//! RAH-10 setup in "Bank hinzufügen": pick a Commerzbank keyfile, check it locally and hand its
//! content to `Vault::add_rah10_connection` (Mac: `Rah10AddForm`, `Rah10KeyfileReader`).
//! If the file lacks the bank's public keys, they are fetched with an anonymous first-key request
//! and accepted only with both SHA-256 hashes typed in from an independent Commerzbank source.
//! Only the path is kept between picking and adding; the content is never shown or logged,
//! and log lines pass through `sanitize_report_text` with path and file name as known terms.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use girocrab_core::connectors::fints::bank_keys::{self, KEY_SOURCE, Rah10BankKeyCandidate};
use girocrab_core::i18n::tr;
use girocrab_core::{CoreError, Vault};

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

/// Core message when the file lacks the bank's public keys (`connectors/fints/rah10.rs`). The core
/// points to the setup dialog, which fetches and confirms them.
const MISSING_BANK_KEYS: &str = "Öffentliche Bankschlüssel fehlen. Bitte im Einrichtungsdialog die Bankschlüssel abrufen und ihre Prüfwerte unabhängig mit der Commerzbank-Quelle vergleichen.";

const MISSING_BANK_KEYS_TEXT: &str = "Diese Schlüsseldatei enthält die öffentlichen Bankschlüssel nicht. Bitte die Schlüssel abrufen und ihre Prüfwerte mit der offiziellen Commerzbank-Quelle vergleichen.";

fn lacks_bank_keys(error: &CoreError) -> bool {
    matches!(error, CoreError::InvalidInput { message } if message == tr(MISSING_BANK_KEYS))
}

/// Core error (already localised) as the visible dialog text.
pub fn core_error_text(error: &CoreError) -> String {
    if lacks_bank_keys(error) {
        return MISSING_BANK_KEYS_TEXT.into();
    }
    match error.to_string().trim() {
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
    /// Counts the picks that reached `select`; only the newest one may store its path. Never reset.
    pick: u64,
    /// The chosen file and the pick that stored it.
    path: Option<(u64, PathBuf)>,
}

impl Selection {
    const fn new() -> Self {
        Self {
            generation: 0,
            pick: 0,
            path: None,
        }
    }

    /// `None` for a pick from an earlier opening: it must not overtake a current one.
    fn begin_pick(&mut self, generation: u64) -> Option<u64> {
        if self.generation != generation {
            return None;
        }
        self.pick += 1;
        // The user has replaced the file: the previous one must not be added any more.
        self.path = None;
        Some(self.pick)
    }

    /// Neither a reset nor a newer pick has happened since this one started.
    fn is_current(&self, generation: u64, pick: u64) -> bool {
        self.generation == generation && self.pick == pick
    }

    /// Stores the outcome of a pick unless a reset or a newer pick overtook it (`None`).
    fn finish_pick(
        &mut self,
        path: &Path,
        generation: u64,
        pick: u64,
        checked: Result<u64, KeyfileError>,
    ) -> Option<Result<String, KeyfileError>> {
        if !self.is_current(generation, pick) {
            return None;
        }
        Some(match checked {
            Ok(len) => {
                self.path = Some((pick, path.to_path_buf()));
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

    /// Forgets the file only while it is still the one stored by `pick`. Picks still being
    /// read stay valid.
    fn forget_if(&mut self, pick: u64) {
        if self
            .path
            .as_ref()
            .is_some_and(|(stored, _)| *stored == pick)
        {
            self.path = None;
        }
    }
}

static SELECTION: Mutex<Selection> = Mutex::new(Selection::new());

pub fn generation() -> u64 {
    SELECTION.lock().unwrap().generation
}

/// Dialog opened, setup done: forget the file and discard picks still in flight.
pub fn forget_selection() {
    cancel_fetch();
    SELECTION.lock().unwrap().forget();
}

pub fn is_current(generation: u64, pick: u64) -> bool {
    SELECTION.lock().unwrap().is_current(generation, pick)
}

/// A file was chosen: drops the previous one and numbers this pick. `None`: stale dialog.
pub fn begin_pick(generation: u64) -> Option<u64> {
    SELECTION.lock().unwrap().begin_pick(generation)
}

/// Checks the picked file and remembers its path. Returns the label or error;
/// `None`: a reset or a newer pick overtook this one.
pub fn select(path: PathBuf, generation: u64, pick: u64) -> Option<Result<String, String>> {
    let checked = read_keyfile(&path).map(|b| b.len() as u64);
    let outcome = SELECTION
        .lock()
        .unwrap()
        .finish_pick(&path, generation, pick, checked)?;
    Some(outcome.map_err(|e| {
        log_failure(&path, e.user_text());
        e.user_text().into()
    }))
}

/// The chosen file, taken at submit time so a delayed worker cannot see a later choice.
pub fn selected() -> Option<(u64, PathBuf)> {
    SELECTION.lock().unwrap().path.clone()
}

/// Reads the file taken at submit time again.
fn selected_keyfile(selected: Option<(u64, PathBuf)>) -> Result<(u64, PathBuf, Vec<u8>), String> {
    let (pick, path) = selected.ok_or_else(|| KeyfileError::NoFile.user_text().to_string())?;
    let bytes = read_keyfile(&path).map_err(|e| {
        log_failure(&path, e.user_text());
        e.user_text().to_string()
    })?;
    Ok((pick, path, bytes))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddOutcome {
    Added(String),
    /// The file has no public bank keys: fetch and confirm them first.
    NeedsBankKeys,
}

fn added(pick: u64) -> AddOutcome {
    // A lock or a newer pick meanwhile: leave that selection alone.
    SELECTION.lock().unwrap().forget_if(pick);
    AddOutcome::Added(format!(
        "{DISPLAY_NAME} (Schlüsseldatei) hinzugefügt. Mit „Jetzt abrufen“ starten Sie den ersten Abruf."
    ))
}

fn failed(path: &Path, error: &CoreError) -> String {
    let msg = core_error_text(error);
    log_failure(path, &msg);
    msg
}

/// Worker thread: hands the file content to the core.
pub fn add(
    vault: &Vault,
    password: String,
    selected: Option<(u64, PathBuf)>,
) -> Result<AddOutcome, String> {
    if password.is_empty() {
        return Err(KeyfileError::NoPassword.user_text().into());
    }
    let (pick, path, bytes) = selected_keyfile(selected)?;
    match vault.add_rah10_connection(bytes, password, DISPLAY_NAME.into()) {
        Ok(_) => Ok(added(pick)),
        Err(e) if lacks_bank_keys(&e) => {
            log_failure(&path, "Öffentliche Bankschlüssel fehlen");
            Ok(AddOutcome::NeedsBankKeys)
        }
        Err(e) => Err(failed(&path, &e)),
    }
}

/// Fetched candidates, bound to the file they were fetched for. Untrusted until confirmed.
struct BankKeys {
    /// The only fetch still wanted: a newer fetch or a cancel advances it.
    attempt: u64,
    pick: u64,
    candidates: Vec<Rah10BankKeyCandidate>,
}

impl BankKeys {
    fn begin_attempt(&mut self) -> u64 {
        self.attempt += 1;
        self.attempt
    }

    /// Stores the answer unless its fetch was given up meanwhile.
    fn commit(&mut self, attempt: u64, pick: u64, candidates: Vec<Rah10BankKeyCandidate>) -> bool {
        if self.attempt != attempt {
            return false;
        }
        self.pick = pick;
        self.candidates = candidates;
        true
    }

    fn for_pick(&self, pick: u64) -> Option<&[Rah10BankKeyCandidate]> {
        (self.pick == pick && self.candidates.len() == 2).then_some(&self.candidates)
    }
}

static BANK_KEYS: Mutex<BankKeys> = Mutex::new(BankKeys {
    attempt: 0,
    pick: 0,
    candidates: Vec::new(),
});

/// One row in the bank-key confirmation section of the dialog.
#[derive(Debug, Clone)]
pub struct BankKeyRow {
    pub title: String,
    pub fingerprint: String,
}

/// Official source of the public bank keys, for the independent comparison.
pub fn key_source_url() -> &'static str {
    KEY_SOURCE
}

const FETCH_CANCELLED: &str = "Der Abruf der Bankschlüssel wurde abgebrochen.";

/// Numbers a new fetch; any earlier one is given up.
pub fn begin_fetch() -> u64 {
    BANK_KEYS.lock().unwrap().begin_attempt()
}

/// Dialog closed or timed out: a fetch still running must neither contact the bank nor store keys.
pub fn cancel_fetch() {
    BANK_KEYS.lock().unwrap().begin_attempt();
}

/// Anonymous first-key request for the BLZ of the selected file. `before_contact` runs right
/// before the request and can forbid it (banking policy).
pub fn fetch_bank_keys(
    vault: Arc<Vault>,
    password: String,
    selected: Option<(u64, PathBuf)>,
    attempt: u64,
    before_contact: impl FnOnce() -> Result<(), String>,
) -> Result<Vec<BankKeyRow>, String> {
    if password.is_empty() {
        return Err(KeyfileError::NoPassword.user_text().into());
    }
    let (pick, path, bytes) = selected_keyfile(selected)?;
    let info = bank_keys::inspect_rah10_keyfile(bytes, password).map_err(|e| failed(&path, &e))?;
    let runtime = crate::tokio_runtime()?;
    before_contact()?;
    if BANK_KEYS.lock().unwrap().attempt != attempt {
        return Err(FETCH_CANCELLED.into());
    }
    let mut candidates = runtime
        .block_on(vault.rah10_bank_key_candidates(info.blz.clone()))
        .map_err(|e| failed(&path, &e))?;
    candidates.sort_by(|a, b| a.key_type.cmp(&b.key_type));
    let complete = matches!(candidates.as_slice(), [s, v] if s.key_type == "S" && v.key_type == "V")
        && candidates.iter().all(|c| c.blz == info.blz);
    if !complete {
        log_failure(&path, "Unvollständige Bankschlüssel-Antwort");
        return Err("Die Bank hat nicht beide öffentlichen Bankschlüssel geliefert. Bitte erneut versuchen.".into());
    }
    let rows = candidates.iter().map(candidate_row).collect();
    if !BANK_KEYS.lock().unwrap().commit(attempt, pick, candidates) {
        return Err(FETCH_CANCELLED.into());
    }
    Ok(rows)
}

fn candidate_row(c: &Rah10BankKeyCandidate) -> BankKeyRow {
    let kind = if c.key_type == "S" {
        "Signaturschlüssel"
    } else {
        "Verschlüsselungsschlüssel"
    };
    BankKeyRow {
        title: format!(
            "{kind} · {} Bit · Schlüssel {}, Version {}",
            c.bits, c.number, c.version
        ),
        fingerprint: c.fingerprint.clone(),
    }
}

fn normalize_fingerprint(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect::<String>()
        .to_ascii_uppercase()
}

fn matches_candidates(candidates: &[Rah10BankKeyCandidate], sign: &str, encrypt: &str) -> bool {
    matches!(candidates, [s, v]
        if normalize_fingerprint(sign) == normalize_fingerprint(&s.fingerprint)
            && normalize_fingerprint(encrypt) == normalize_fingerprint(&v.fingerprint))
}

/// Whether both typed hashes match the candidates for the selected file. Only enables
/// "Hinzufügen"; the core checks the hashes again on import.
pub fn keys_confirmed(sign: &str, encrypt: &str) -> bool {
    let Some((pick, _)) = selected() else {
        return false;
    };
    BANK_KEYS
        .lock()
        .unwrap()
        .for_pick(pick)
        .is_some_and(|c| matches_candidates(c, sign, encrypt))
}

/// Imports the keyfile together with the fetched candidates and the two confirmed hashes.
pub fn add_with_bank_keys(
    vault: &Vault,
    password: String,
    selected: Option<(u64, PathBuf)>,
    expected: Vec<String>,
) -> Result<AddOutcome, String> {
    if password.is_empty() {
        return Err(KeyfileError::NoPassword.user_text().into());
    }
    let (pick, path, bytes) = selected_keyfile(selected)?;
    let candidates = BANK_KEYS.lock().unwrap().for_pick(pick).map(<[_]>::to_vec);
    let candidates = candidates.ok_or("Bitte die öffentlichen Bankschlüssel erneut abrufen.")?;
    match vault.add_rah10_connection_with_bank_keys(
        bytes,
        password,
        DISPLAY_NAME.into(),
        candidates,
        expected,
    ) {
        Ok(_) => Ok(added(pick)),
        Err(e) => Err(failed(&path, &e)),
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

/// Same for the bank key fetch, which adds nothing and whose late answer is discarded.
pub fn fetch_guard_error_text(cause: &str, timeout_secs: u64) -> String {
    if cause.starts_with("timeout") {
        format!(
            "Zeitüberschreitung: Der Abruf der Bankschlüssel kam nach {timeout_secs} Sekunden nicht zurück. Bitte erneut abrufen."
        )
    } else {
        "Interner Fehler beim Abruf der Bankschlüssel. Bitte erneut versuchen und den Fehler über „Problem melden“ schicken.".into()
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
        let msg = core_error_text(&invalid(
            "Die Schlüsseldatei enthält keinen unterstützten Commerzbank-Zugang.",
        ));
        assert!(msg.ends_with("keinen unterstützten Commerzbank-Zugang."));
    }

    fn invalid(message: &str) -> CoreError {
        CoreError::InvalidInput {
            message: message.into(),
        }
    }

    fn begin(sel: &mut Selection) -> u64 {
        sel.begin_pick(sel.generation).unwrap()
    }

    fn pick(sel: &mut Selection, name: &str, len: u64) -> u64 {
        let generation = sel.generation;
        let n = begin(sel);
        sel.finish_pick(Path::new(name), generation, n, Ok(len))
            .unwrap()
            .unwrap();
        n
    }

    fn stored(sel: &Selection) -> Option<&Path> {
        sel.path.as_ref().map(|(_, p)| p.as_path())
    }

    #[test]
    fn an_older_pick_finishing_late_does_not_replace_the_newer_one() {
        let mut sel = Selection::new();
        let generation = sel.generation;
        let first = begin(&mut sel);
        let second = begin(&mut sel);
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
        assert_eq!(stored(&sel), Some(Path::new("zwei.key")));
    }

    #[test]
    fn a_failing_older_pick_does_not_clear_the_newer_selection() {
        let mut sel = Selection::new();
        let generation = sel.generation;
        let first = begin(&mut sel);
        pick(&mut sel, "neu.key", 2048);
        assert!(
            sel.finish_pick(
                Path::new("alt.key"),
                generation,
                first,
                Err(KeyfileError::Unreadable)
            )
            .is_none()
        );
        assert_eq!(stored(&sel), Some(Path::new("neu.key")));
    }

    #[test]
    fn a_pick_started_before_a_reset_is_dropped() {
        let mut sel = Selection::new();
        let generation = sel.generation;
        let n = begin(&mut sel);
        sel.forget();
        assert!(
            sel.finish_pick(Path::new("alt.key"), generation, n, Ok(1024))
                .is_none()
        );
        assert_eq!(sel.path, None);
    }

    #[test]
    fn a_stale_worker_does_not_invalidate_the_current_pick() {
        let mut sel = Selection::new();
        let old = sel.generation;
        sel.forget();
        let generation = sel.generation;
        let n = begin(&mut sel);
        assert_eq!(sel.begin_pick(old), None);
        assert!(sel.is_current(generation, n));
    }

    #[test]
    fn choosing_another_file_drops_the_previous_one_while_it_is_checked() {
        let mut sel = Selection::new();
        pick(&mut sel, "a.key", 1024);
        begin(&mut sel);
        assert_eq!(sel.path, None);
    }

    #[test]
    fn a_label_is_outdated_once_a_newer_pick_started() {
        let mut sel = Selection::new();
        let first = pick(&mut sel, "eins.key", 1024);
        let generation = sel.generation;
        assert!(sel.is_current(generation, first));
        begin(&mut sel);
        assert!(!sel.is_current(generation, first));
    }

    #[test]
    fn finishing_an_add_keeps_a_newer_selection() {
        let mut sel = Selection::new();
        // the add timed out, then the user picks file B in the same opening
        let a = pick(&mut sel, "a.key", 1024);
        let generation = sel.generation;
        let b = begin(&mut sel);
        sel.forget_if(a);
        assert_eq!(stored(&sel), None);
        assert!(
            sel.finish_pick(Path::new("b.key"), generation, b, Ok(1024))
                .is_some()
        );
        sel.forget_if(a);
        assert_eq!(stored(&sel), Some(Path::new("b.key")));
        sel.forget_if(b);
        assert_eq!(sel.path, None);
    }

    fn candidate(key_type: &str, fingerprint: &str) -> Rah10BankKeyCandidate {
        Rah10BankKeyCandidate {
            blz: "50040000".into(),
            user_id: "1234567890".into(),
            key_type: key_type.into(),
            number: 1,
            version: 2,
            public_key_der: vec![],
            fingerprint: fingerprint.into(),
            bits: 2048,
        }
    }

    #[test]
    fn both_hashes_must_match_in_their_own_field() {
        let keys = [candidate("S", "AA:BB "), candidate("V", "ccdd")];
        assert!(matches_candidates(&keys, " aa:bb ", "CC:DD"));
        assert!(!matches_candidates(&keys, "aabb", ""));
        assert!(!matches_candidates(&keys, "ccdd", "aabb"));
        assert!(!matches_candidates(&[], "", ""));
    }

    #[test]
    fn fetched_keys_only_count_for_the_file_they_were_fetched_for() {
        let keys = BankKeys {
            attempt: 0,
            pick: 3,
            candidates: vec![candidate("S", "aa"), candidate("V", "bb")],
        };
        assert!(keys.for_pick(3).is_some());
        assert!(keys.for_pick(4).is_none());
    }

    #[test]
    fn a_given_up_fetch_does_not_replace_newer_keys() {
        let mut keys = BankKeys {
            attempt: 0,
            pick: 0,
            candidates: Vec::new(),
        };
        let slow = keys.begin_attempt();
        let newer = keys.begin_attempt();
        let pair = |fp: &str| vec![candidate("S", fp), candidate("V", fp)];
        assert!(keys.commit(newer, 2, pair("new")));
        assert!(!keys.commit(slow, 1, pair("old")));
        assert_eq!(keys.for_pick(2).unwrap()[0].fingerprint, "new");
    }

    #[test]
    fn missing_bank_keys_are_recognised_and_explained() {
        let text = core_error_text(&invalid(tr(MISSING_BANK_KEYS)));
        assert_eq!(text, MISSING_BANK_KEYS_TEXT);
    }

    #[test]
    fn guard_texts_name_the_key_file_not_a_bank() {
        let timeout = guard_error_text("timeout still_running=true", 30);
        assert!(timeout.contains("Schlüsseldatei") && timeout.contains("30 Sekunden"));
        let panic = guard_error_text("panic", 30);
        assert!(panic.contains("Schlüsseldatei") && !panic.contains("Bank"));
        let fetch = fetch_guard_error_text("timeout still_running=true", 30);
        assert!(fetch.contains("Bankschlüssel") && !fetch.contains("Zugang"));
    }
}
