//! BankingPolicy for Windows: evaluates the signed `banking-policy.json` for distribution
//! `windows` (docs/banking-policy.md) and hands the result to the core (`banking_gate`). The file
//! can only restrict. A policy whose signature does not verify blocks all banks (fail closed).
//!
//! Same rules as on macOS and Linux: the policy bundled at build time is the floor, a newer one
//! is fetched before bank contact (at most every 15 minutes) and kept next to the vault, the
//! higher `sequence` wins. Without a successful online check the bundled policy counts for 90
//! days after the build; an online check counts for 90 days too. After that bank contact stops
//! until a check succeeds.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};

pub const DISTRIBUTION: &str = "windows";
/// `BankingPolicy.publicKeys` (raw 32-byte Ed25519 keys, base64).
const PUBLIC_KEYS: &[&str] = &["sy8puSCv1QXXl0hU5cYaPaaShIltXDIXiKLRXLuNW+A="];
/// Optional ML-DSA-65 public keys (raw 1952 bytes, base64); enforced once populated.
const PQ_PUBLIC_KEYS: &[&str] = &[];
const BUNDLED_JSON: &[u8] = include_bytes!("../../policy/banking-policy.json");
const BUNDLED_SIG: &[u8] = include_bytes!("../../policy/banking-policy.json.sig");
const BUNDLED_PQ_SIG: &[u8] = include_bytes!("../../policy/banking-policy.json.mldsa65.sig");

#[derive(Debug, Deserialize)]
struct Rule {
    distribution: Vec<String>,
    channels: Option<Vec<String>>,
    #[serde(rename = "minimumVersion")]
    minimum_version: String,
    connectors: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Document {
    schema: i64,
    #[serde(default)]
    sequence: u64,
    rules: Vec<Rule>,
}

const URL: &str =
    "https://raw.githubusercontent.com/GiroCrab/GiroCrab/main/policy/banking-policy.json";
const MAX_BYTES: usize = 64 * 1024;
const FRESHNESS: Duration = Duration::from_secs(15 * 60);
const GRACE: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const BLOCKED: &str = "Diese Version darf wegen einer Sicherheitssperre keine Bank abrufen. \
                       Bitte aktualisieren Sie GiroCrab.";
const UNCHECKED: &str = "Sicherheitsprüfung nicht möglich. GiroCrab konnte nicht prüfen, ob diese \
                         Version noch sicher mit Banken kommunizieren darf. Bitte später erneut \
                         versuchen oder in der Firewall Verbindungen zu raw.githubusercontent.com \
                         erlauben.";

/// A verified policy file as fetched: what is kept next to the vault.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Stored {
    json: String,
    signature: String,
    #[serde(default)]
    pq_signature: String,
    /// When it was verified online (Unix seconds).
    checked: u64,
}

#[derive(Default)]
struct State {
    loaded: bool,
    online: Option<Stored>,
    /// Last successful online check in this run (for `FRESHNESS`).
    last_check: Option<SystemTime>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static STORE: OnceLock<PathBuf> = OnceLock::new();
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Where the last policy verified online is kept: next to the vault. Call once at start.
pub fn init(vault_path: &Path) {
    let _ = STORE.set(vault_path.with_file_name("banking-policy.json"));
}

fn decode(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .unwrap_or_default()
}

fn sequence(stored: &Stored) -> Option<u64> {
    let (json, sig, pq) = (
        decode(&stored.json),
        decode(&stored.signature),
        decode(&stored.pq_signature),
    );
    if !verify(&json, &sig, &pq) {
        return None;
    }
    serde_json::from_slice::<Document>(&json)
        .ok()
        .map(|d| d.sequence)
}

fn bundled_sequence() -> u64 {
    serde_json::from_slice::<Document>(BUNDLED_JSON).map_or(0, |d| d.sequence)
}

/// An online check, and a build, count for `GRACE`.
fn within_grace(since: Option<u64>, now: SystemTime) -> bool {
    since.is_some_and(|secs| {
        now.duration_since(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap_or_default()
            < GRACE
    })
}

fn build_unix() -> Option<u64> {
    env!("GIROCRAB_BUILD_UNIX").parse().ok()
}

/// What applies to `version` at `now`: the block and the message for the core.
fn decide(online: Option<&Stored>, version: &str, now: SystemTime) -> (Block, &'static str) {
    // the higher sequence wins; a stored file that no longer verifies does not count
    let online = online.filter(|s| sequence(s).is_some_and(|n| n >= bundled_sequence()));
    let block = match online {
        Some(s) => evaluate(
            &decode(&s.json),
            &decode(&s.signature),
            &decode(&s.pq_signature),
            version,
        ),
        None => evaluate(BUNDLED_JSON, BUNDLED_SIG, BUNDLED_PQ_SIG, version),
    };
    let checked = online.map(|s| s.checked);
    let current = within_grace(checked, now) || within_grace(build_unix(), now);
    conclude(block, current)
}

/// What a policy allows: `current` says whether an online check or the build still counts.
/// Without it a policy that blocks some banks only says nothing about the others, so every
/// bank contact stops.
fn conclude(block: Option<Block>, current: bool) -> (Block, &'static str) {
    let closed = Block {
        all: true,
        connector_ids: vec![],
    };
    match block {
        None => (closed, BLOCKED),
        Some(b) if b.all => (b, BLOCKED),
        Some(_) if !current => (closed, UNCHECKED),
        Some(b) if b.is_blocked() => (b, BLOCKED),
        Some(b) => (b, ""),
    }
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(State::default);
    if !st.loaded {
        st.loaded = true;
        st.online = STORE
            .get()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Stored>(&b).ok())
            .filter(|s| sequence(s).is_some());
    }
    f(st)
}

/// The system `curl`, as for the update check: no HTTP crate needed.
fn curl(url: &str) -> Result<Vec<u8>, String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["--proto", "=https", "--tlsv1.2", "--fail", "--silent"])
        .args(["--show-error", "--max-time", "10", "--max-filesize"])
        .args([&MAX_BYTES.to_string(), "-A", "GiroCrab-Windows", url])
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashing up behind the GUI
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() && out.stdout.len() <= MAX_BYTES {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Writes a complete policy to a unique temp file, flushes it and replaces `path` in one
/// atomic rename (as on Android). A full disk or crash mid-write leaves the previous file
/// intact instead of a torn one; `create_new` keeps concurrent writers off the same temp path.
fn persist(path: &Path, stored: &Stored) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(stored)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("banking-policy.json");
    let tmp = path.with_file_name(format!("{name}.{}-{seq}-{nonce}.tmp", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Takes a fetched file if signature and `sequence` are valid; anything else changes nothing.
/// The new policy applies in this run even when persistence fails, but `last_check` is only
/// stamped after an atomic write succeeded so a failed write does not suppress retries for
/// `FRESHNESS`.
fn accept(
    st: &mut State,
    json: &[u8],
    sig: &[u8],
    pq_sig: &[u8],
    now: SystemTime,
    store: Option<&Path>,
) -> bool {
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let fetched = Stored {
        json: b64(json),
        signature: b64(sig),
        pq_signature: b64(pq_sig),
        checked: now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
    };
    let known = st
        .online
        .as_ref()
        .and_then(sequence)
        .unwrap_or(0)
        .max(bundled_sequence());
    if sequence(&fetched).is_none_or(|n| n < known) {
        return false;
    }
    let persisted = store.is_none_or(|p| persist(p, &fetched).is_ok());
    st.online = Some(fetched);
    if persisted {
        st.last_check = Some(now);
    }
    persisted
}

/// Fetches and verifies the policy unless the last successful check is younger than
/// `FRESHNESS`, then applies it. Blocks for the download: call it off the UI thread.
pub fn refresh(version: &str) -> Block {
    let fresh = with_state(|st| {
        st.last_check
            .is_some_and(|t| t.elapsed().unwrap_or(FRESHNESS) < FRESHNESS)
    });
    if !fresh && let (Ok(json), Ok(sig)) = (curl(URL), curl(&format!("{URL}.sig"))) {
        let pq_sig = if PQ_PUBLIC_KEYS.is_empty() {
            vec![]
        } else {
            curl(&format!("{URL}.mldsa65.sig")).unwrap_or_default()
        };
        with_state(|st| {
            accept(
                st,
                &json,
                &sig,
                &pq_sig,
                SystemTime::now(),
                STORE.get().map(PathBuf::as_path),
            )
        });
    }
    apply(version)
}

#[derive(Debug, PartialEq, Eq, Default)]
pub struct Block {
    pub all: bool,
    pub connector_ids: Vec<String>,
}

impl Block {
    pub fn is_blocked(&self) -> bool {
        self.all || !self.connector_ids.is_empty()
    }
}

pub(crate) fn verify(json: &[u8], sig: &[u8], pq_sig: &[u8]) -> bool {
    girocrab_core::policy_signature::verify_hybrid_policy(
        json,
        sig,
        PUBLIC_KEYS,
        (!pq_sig.is_empty()).then_some(pq_sig),
        PQ_PUBLIC_KEYS,
    )
}

/// Numeric dotted comparison; anything after the first `-` is ignored.
pub(crate) fn version_lt(a: &str, b: &str) -> bool {
    let parts = |s: &str| -> Vec<u64> {
        s.split('-')
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| {
                p.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    };
    let (mut pa, mut pb) = (parts(a), parts(b));
    let n = pa.len().max(pb.len());
    pa.resize(n, 0);
    pb.resize(n, 0);
    pa < pb
}

fn channel(version: &str) -> &'static str {
    if version.contains('-') || version.split('.').count() >= 4 {
        "nightly"
    } else {
        "stable"
    }
}

/// Block for `version` according to a signed document; `None` = document invalid.
fn evaluate(json: &[u8], sig: &[u8], pq_sig: &[u8], version: &str) -> Option<Block> {
    if !verify(json, sig, pq_sig) {
        return None;
    }
    let doc: Document = serde_json::from_slice(json)
        .ok()
        .filter(|d: &Document| d.schema == 1)?;
    let mut block = Block::default();
    for r in doc.rules.iter().filter(|r| {
        r.distribution.iter().any(|d| d == DISTRIBUTION)
            && r.channels
                .as_ref()
                .is_none_or(|c| c.iter().any(|c| c == channel(version)))
            && version_lt(version, &r.minimum_version)
    }) {
        match r.connectors.as_ref().filter(|c| !c.is_empty()) {
            None => block.all = true,
            Some(ids) => block.connector_ids.extend(ids.iter().cloned()),
        }
    }
    Some(block)
}

/// Evaluates the policy known now (bundled, or a newer one verified online) and applies it to
/// the core's process-wide banking gate. Never touches the network.
pub fn apply(version: &str) -> Block {
    let (block, message) = with_state(|st| decide(st.online.as_ref(), version, SystemTime::now()));
    if block.is_blocked() {
        girocrab_core::banking_gate::set_banking_block(
            block.all,
            block.connector_ids.clone(),
            message.into(),
        );
    } else {
        girocrab_core::banking_gate::clear_banking_block();
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_policy_verifies_and_does_not_block_current_version() {
        let b = evaluate(
            BUNDLED_JSON,
            BUNDLED_SIG,
            BUNDLED_PQ_SIG,
            env!("CARGO_PKG_VERSION"),
        );
        assert_eq!(b, Some(Block::default()));
    }

    #[test]
    fn tampered_policy_fails_closed() {
        assert_eq!(
            evaluate(
                b"{\"schema\":1,\"rules\":[]}",
                BUNDLED_SIG,
                BUNDLED_PQ_SIG,
                "1.0.0"
            ),
            None
        );
    }

    fn bundled_as_stored(checked: u64) -> Stored {
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        Stored {
            json: b64(BUNDLED_JSON),
            signature: b64(BUNDLED_SIG),
            pq_signature: b64(BUNDLED_PQ_SIG),
            checked,
        }
    }

    /// Without an online check the bundled policy counts for 90 days after the build, an
    /// online check for 90 days too; after both, bank contact stops until a check succeeds.
    #[test]
    fn unchecked_build_stops_after_the_grace_period() {
        let version = env!("CARGO_PKG_VERSION");
        let build = UNIX_EPOCH + Duration::from_secs(build_unix().unwrap());
        let open = |online: Option<&Stored>, now| !decide(online, version, now).0.is_blocked();
        assert!(open(None, build + GRACE - Duration::from_secs(1)));
        let late = build + GRACE + Duration::from_secs(1);
        let (block, message) = decide(None, version, late);
        assert!(block.all && message == UNCHECKED);
        // a check that succeeded less than 90 days before carries the device
        let recent = bundled_as_stored(late.duration_since(UNIX_EPOCH).unwrap().as_secs() - 60);
        assert!(open(Some(&recent), late));
        assert!(!open(Some(&recent), late + GRACE));
    }

    #[test]
    fn an_expired_check_stops_the_banks_the_policy_leaves_open_too() {
        let some = || Block {
            all: false,
            connector_ids: vec!["fints".into()],
        };
        assert_eq!(conclude(Some(some()), true), (some(), BLOCKED));
        let (block, message) = conclude(Some(some()), false);
        assert!(block.all && message == UNCHECKED);
        assert_eq!(conclude(Some(Block::default()), true).1, "");
    }

    #[test]
    fn fetched_policy_needs_signature_and_sequence() {
        let now = SystemTime::now();
        let mut st = State::default();
        assert!(!accept(
            &mut st,
            b"{\"schema\":1,\"sequence\":99,\"rules\":[]}",
            BUNDLED_SIG,
            BUNDLED_PQ_SIG,
            now,
            None
        ));
        assert!(st.online.is_none() && st.last_check.is_none());
        assert!(accept(
            &mut st,
            BUNDLED_JSON,
            BUNDLED_SIG,
            BUNDLED_PQ_SIG,
            now,
            None
        ));
        assert_eq!(
            st.online.as_ref().and_then(sequence),
            Some(bundled_sequence())
        );
        assert_eq!(st.last_check, Some(now));
        // a stored file that was changed afterwards does not count
        let mut tampered = bundled_as_stored(1);
        tampered.json = base64::engine::general_purpose::STANDARD.encode(b"{}");
        assert_eq!(sequence(&tampered), None);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "girocrab-policy-{}-{}-{}-{}",
            tag,
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn accept_persists_via_temp_rename_and_stamps_last_check_only_on_success() {
        let dir = temp_dir("accept");
        let path = dir.join("banking-policy.json");
        let now = SystemTime::now();

        let mut st = State::default();
        assert!(accept(
            &mut st,
            BUNDLED_JSON,
            BUNDLED_SIG,
            BUNDLED_PQ_SIG,
            now,
            Some(&path)
        ));
        assert_eq!(st.last_check, Some(now));
        let saved: Stored = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved.json, bundled_as_stored(0).json);
        assert_eq!(saved.signature, bundled_as_stored(0).signature);
        assert_eq!(
            saved.checked,
            now.duration_since(UNIX_EPOCH).unwrap().as_secs()
        );
        // the temp file was renamed away, not left behind
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

        // A failed rename (target is a directory) must not stamp last_check; the newer
        // policy still applies in memory so this run is not left on an older block.
        let blocked = dir.join("blocked-policy.json");
        std::fs::create_dir(&blocked).unwrap();
        let mut failed = State::default();
        let later = now + Duration::from_secs(60);
        assert!(!accept(
            &mut failed,
            BUNDLED_JSON,
            BUNDLED_SIG,
            BUNDLED_PQ_SIG,
            later,
            Some(&blocked)
        ));
        assert_eq!(failed.last_check, None);
        assert!(failed.online.is_some());
        assert!(blocked.is_dir());
        assert!(
            !std::fs::read_dir(&dir).unwrap().any(|e| e
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "tmp"))
        );
        // the previous persisted policy is still intact
        assert_eq!(
            std::fs::read(&path).unwrap(),
            serde_json::to_vec(&saved).unwrap()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn concurrent_persists_never_leave_a_torn_policy_or_temp_files() {
        let dir = temp_dir("concurrent");
        let path = dir.join("banking-policy.json");
        let threads: Vec<_> = (0..4u64)
            .map(|i| {
                let p = path.clone();
                std::thread::spawn(move || {
                    for k in 0..8u64 {
                        let stored = bundled_as_stored(i * 8 + k + 1);
                        let _ = persist(&p, &stored);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let saved: Stored = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!((1..=32).contains(&saved.checked));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn version_order() {
        assert!(version_lt("0.7.2", "0.7.10"));
        assert!(!version_lt("0.7.5", "0.7.5"));
        assert!(version_lt("0.7", "0.7.1"));
    }
}
