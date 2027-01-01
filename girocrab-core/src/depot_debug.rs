//! Structural, non-sensitive trace of depot/holdings syncs.
//!
//! **Off by default.** Only active when the environment variable
//! `GIROCRAB_DEPOT_DEBUG=1` is set; then it appends to
//! `girocrab-depot-debug.log` in the per-user temporary directory
//! (`$TMPDIR`). The file is created with mode `0600`, never through a
//! symbolic link, and truncated once it grows beyond 5 MB.
//!
//! NEVER pass account numbers, IBANs, WKNs/ISINs, names or amounts here –
//! only step names, counts, codes and versions.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::Value;

use crate::connectors::FetchResult;
use crate::error::{CoreError, CoreResult};

/// Environment switch (`1` = on).
pub const ENV: &str = "GIROCRAB_DEPOT_DEBUG";
const FILE_NAME: &str = "girocrab-depot-debug.log";
/// Size cap: a larger log is truncated before the next line is written.
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// Whether `GIROCRAB_DEPOT_DEBUG=1` is set (read once per process).
pub fn enabled() -> bool {
    #[cfg(test)]
    if CAPTURED.with_borrow(Option::is_some) {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENV).is_ok_and(|v| v.trim() == "1"))
}

/// Location of the log (per-user temporary directory).
pub fn path() -> PathBuf {
    std::env::temp_dir().join(FILE_NAME)
}

pub fn log(msg: &str) {
    #[cfg(test)]
    if CAPTURED.with_borrow_mut(|c| c.as_mut().map(|c| c.push(msg.into())).is_some()) {
        return;
    }
    if enabled() {
        let _ = append(&path(), msg);
    }
}

#[cfg(test)]
thread_local! {
    static CAPTURED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// What `run` logs on this thread with the switch on.
#[cfg(test)]
pub(crate) fn captured(run: impl FnOnce()) -> Vec<String> {
    CAPTURED.set(Some(Vec::new()));
    run();
    CAPTURED.take().unwrap()
}

/// A field name as the log may show it. A key can be an identifier itself (ISIN, account number,
/// UUID): only letters and `_` pass, with at most one digit at the end (`assetClass1`), and nothing
/// shaped like an ISIN. A leading `?` marks a field the connector does not know.
pub(crate) fn key_name(key: &str) -> &str {
    let name = key.strip_prefix('?').unwrap_or(key);
    let letters = name.strip_suffix(|c: char| c.is_ascii_digit());
    let letters = letters.unwrap_or(name);
    let isin = name.len() == 12
        && name
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    let plain = !letters.is_empty()
        && name.len() <= 32
        && !isin
        && letters
            .bytes()
            .all(|c| c.is_ascii_alphabetic() || c == b'_');
    if plain { key } else { "<id>" }
}

/// Layout of an answer: keys and value types only, never a value.
pub(crate) fn shape(v: &Value, depth: u8) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(_) => "bool".into(),
        Value::Number(_) => "num".into(),
        Value::String(_) => "str".into(),
        Value::Array(a) if a.is_empty() => "[]".into(),
        Value::Array(a) if depth == 0 => format!("[{}]", a.len()),
        Value::Array(a) => format!("[{}x {}]", a.len(), shape(&a[0], depth - 1)),
        Value::Object(m) if depth == 0 => format!("{{{}}}", m.len()),
        Value::Object(m) => {
            let mut fields: Vec<String> = m
                .iter()
                .map(|(k, x)| match x.as_object() {
                    // EquatePlus describes every column with a dozen settings: the names are enough
                    Some(columns) if k.ends_with("entriesConfig") => {
                        let names: Vec<&str> = columns.keys().map(|c| key_name(c)).collect();
                        format!("{}:[{}]", key_name(k), names.join(","))
                    }
                    _ => format!("{}:{}", key_name(k), shape(x, depth - 1)),
                })
                .collect();
            fields.dedup();
            format!("{{{}}}", fields.join(","))
        }
    }
}

/// Layout of one row. A page script that holds fields back adds `shape`: the original row with
/// every value blanked.
pub(crate) fn row_shape(row: &Value) -> String {
    let mut text = shape(row.get("shape").unwrap_or(row), 4);
    text.truncate(2000);
    text
}

/// Number of rows of one step (accounts, holdings, …) and each different layout with its count.
pub(crate) fn layouts<'a>(step: &str, rows: impl IntoIterator<Item = &'a Value>) {
    if !enabled() {
        return;
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows {
        *counts.entry(row_shape(row)).or_default() += 1;
    }
    log(&format!("{step}: {} rows", counts.values().sum::<usize>()));
    for (shape, n) in counts.iter().take(40) {
        log(&format!("{step}: {n}x {shape}"));
    }
    if counts.len() > 40 {
        log(&format!("{step}: {} more layouts", counts.len() - 40));
    }
}

/// The entries of a list; none if it is missing.
pub(crate) fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// Which check turned an answer down, for connectors with one message for all checks. `check` is
/// fixed text or a `shape`, never content; the source line tells apart checks of the same field.
#[track_caller]
pub(crate) fn check_failed(connector: &str, check: &str) {
    let at = std::panic::Location::caller();
    let file = at.file().rsplit(['/', '\\']).next().unwrap_or_default();
    log(&format!(
        "{connector}: check failed: {check} ({file}:{})",
        at.line()
    ));
}

/// How reading a portal snapshot ended; passes the result on.
pub(crate) fn outcome(connector: &str, result: CoreResult<FetchResult>) -> CoreResult<FetchResult> {
    log(&match &result {
        Ok(r) => format!(
            "{connector}: accepted: {} accounts, {} holdings, {} bookings",
            r.accounts.len(),
            r.holdings.len(),
            r.transactions.len()
        ),
        Err(CoreError::Bank { code, .. }) => format!("{connector}: rejected: {code}"),
        Err(_) => format!("{connector}: rejected"),
    });
    result
}

fn open_private(path: &Path) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // owner-only, and never follow a (planted) symbolic link
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = f.metadata()?;
        // a hard link to someone else's file, or a file of another user
        if meta.nlink() > 1 || meta.uid() != crate::sys::getuid() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "debug log is not a private file",
            ));
        }
        // an older, world-readable log from a previous version
        if meta.mode() & 0o077 != 0 {
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(f)
}

fn append(path: &Path, msg: &str) -> std::io::Result<()> {
    let mut f = open_private(path)?;
    if f.metadata()?.len() > MAX_BYTES {
        f.set_len(0)?;
    }
    writeln!(f, "{} {msg}", crate::connectors::today())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn tmp(name: &str) -> PathBuf {
        let p =
            std::env::temp_dir().join(format!("girocrab-debug-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn off_without_env() {
        // the test process never sets GIROCRAB_DEPOT_DEBUG
        if std::env::var(ENV).is_err() {
            assert!(!enabled());
        }
    }

    #[test]
    fn keys_that_are_identifiers_and_blank_rows_stay_out() {
        let row = serde_json::json!({"US0378331005":{"name":"x"},"DE02 1203":1,"a-b":1,"12345":1,
            "":1,"é":1,"assetClass1":"x","ABCDEFGHIJKL":1,"?ABCDEFGHIJK1":1,"?NEW_QTY":{"amount":7777},"list":[]});
        assert_eq!(
            shape(&row, 4),
            "{<id>:num,?NEW_QTY:{amount:num},<id>:num,<id>:{name:str},<id>:num,assetClass1:str,list:[],<id>:num}"
        );
        assert_eq!(key_name(&"x".repeat(33)), "<id>");
        let many: Vec<Value> = (0..50)
            .map(|n| serde_json::json!({["x", "y"][n / 25].repeat(n % 25 + 1): 1}))
            .collect();
        let lines = captured(|| layouts("t", &many));
        assert_eq!(lines.len(), 1 + 40 + 1);
        assert_eq!(lines[41], "t: 10 more layouts");
        assert!(CAPTURED.with_borrow(Option::is_none));
    }

    #[cfg(unix)]
    #[test]
    fn private_file_and_size_cap() {
        use std::os::unix::fs::PermissionsExt;
        let p = tmp("cap");
        append(&p, "one").unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // oversize → truncated before the next line
        let f = OpenOptions::new().append(true).open(&p).unwrap();
        f.set_len(MAX_BYTES + 1).unwrap();
        append(&p, "two").unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.ends_with(" two\n") && !text.contains("one"));
        // a world-readable leftover gets tightened
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        append(&p, "three").unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_file(&p);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink() {
        let target = tmp("target");
        std::fs::write(&target, b"victim\n").unwrap();
        let link = tmp("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(append(&link, "x").is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "victim\n");
        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_file(&target);
    }
}
