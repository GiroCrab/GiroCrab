//! Test-only helpers.
//!
//! [`TempDir`] gives every test its own fresh directory under
//! `$TMPDIR/girocrab-tests/` and removes it (vault file, `-wal`, `-shm`) on
//! drop – also when the test panics. Tests therefore never share or reuse a
//! vault file and no longer leak SQLCipher databases into the temp directory
//! (thousands of leftovers had filled the disk, so parallel `cargo test` runs
//! failed in `Vault::open` with I/O / `PRAGMA key` errors).

use std::path::{Path, PathBuf};

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir()
            .join("girocrab-tests")
            .join(format!("{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Path of `name` inside this directory.
    pub(crate) fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

thread_local! {
    static THREAD_DIR: TempDir = TempDir::new("thread");
}

/// Unique path `name-<uuid>` in a directory owned by the current test thread.
/// For helpers that hand out bare paths: libtest runs every test on its own
/// thread, so the directory is removed when the test finishes.
pub(crate) fn thread_temp_path(name: &str) -> PathBuf {
    THREAD_DIR.with(|d| d.join(&format!("{name}-{}", uuid::Uuid::new_v4())))
}

/// Called by `Vault::open` in unit tests: puts a copy of an empty vault at `path` if there is no
/// file yet. Running every schema step for each new vault was a large part of the test time.
/// The template is made by the real `Vault::open`, once per test binary and key, and lies next
/// to the binary (nextest runs every test in a process of its own). Any problem here only means
/// that the vault is created the normal way.
pub(crate) fn start_from_template(path: &str, key: &[u8]) {
    let path = Path::new(path);
    // Only the simple keys of the tests (`vec![7; 32]`): a random one would never be used again.
    let simple = key.len() >= 16 && key.iter().all(|b| *b == key[0]);
    let Some(dir) = template_dir().filter(|dir| simple && !path.starts_with(dir)) else {
        return;
    };
    if path.exists() || !path.parent().is_some_and(Path::is_dir) {
        return;
    }
    let template = dir.join(format!("{}-{}.db", key[0], key.len()));
    if !template.exists() && make_template(dir, &template, key).is_none() {
        return;
    }
    if std::fs::copy(&template, path).is_err() {
        let _ = std::fs::remove_file(path);
    }
}

/// `<test binary>.vaults/<build>`: a new build may bring a new schema.
fn template_dir() -> Option<&'static Path> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let meta = std::fs::metadata(&exe).ok()?;
        let built = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        let dir = exe
            .with_extension("vaults")
            .join(format!("{}-{}", built.as_nanos(), meta.len()));
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    })
    .as_deref()
}

/// Made under a name of its own and then renamed, so no other test sees half a file.
fn make_template(dir: &Path, template: &Path, key: &[u8]) -> Option<()> {
    let own = dir.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&own).ok()?;
    let file = own.join("v.db");
    let made = crate::vault::Vault::open(file.to_str()?.to_owned(), key.to_vec())
        .ok()
        .map(drop)
        // closing the vault moves everything into the main file
        .filter(|()| !own.join("v.db-wal").exists())
        .and_then(|()| std::fs::rename(&file, template).ok());
    let _ = std::fs::remove_dir_all(&own);
    // another test may have been faster
    made.or_else(|| template.exists().then_some(()))
}

/// `EXPLAIN QUERY PLAN` of `sql`, one line per step joined by " | ". Bind
/// placeholders as the real call does: SQLite plans the statement before it
/// sees their values, so a literal can pick a different index than `?`.
pub(crate) fn query_plan(
    db: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> String {
    db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map(params, |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" | ")
}

#[cfg(test)]
mod tests {
    use super::TempDir;

    #[test]
    fn temp_dirs_are_unique_and_removed_on_drop() {
        let a = TempDir::new("probe");
        let b = TempDir::new("probe");
        assert_ne!(a.path(), b.path());
        std::fs::write(a.join("v.db-wal"), b"x").unwrap();
        let p = a.path().to_path_buf();
        drop(a);
        assert!(!p.exists());
    }
}

/// Tests may only share a template if a new vault holds nothing random: two vaults with the
/// same ids would make merge tests pass for the wrong reason.
#[test]
fn new_vaults_have_the_same_content() {
    let content = |v: &crate::vault::Vault| -> Vec<String> {
        let db = v.db().unwrap();
        let tables: Vec<String> = db
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut rows = Vec::new();
        for table in tables {
            let mut st = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = st.column_count();
            let mut found = st.query([]).unwrap();
            while let Some(r) = found.next().unwrap() {
                let values: Vec<rusqlite::types::Value> =
                    (0..columns).map(|i| r.get_unwrap(i)).collect();
                rows.push(format!("{table}: {values:?}"));
            }
        }
        rows
    };
    let dir = TempDir::new("same-content");
    let open = |name: &str, key: Vec<u8>| {
        let path = dir.join(name).to_string_lossy().into_owned();
        crate::vault::Vault::open(path, key).unwrap()
    };
    // keys that get no template: both vaults go through every schema step
    let key = |n: u8| (0..32).map(|i| i ^ n).collect::<Vec<u8>>();
    let first = content(&open("a.db", key(1)));
    assert_eq!(first, content(&open("b.db", key(2))));
    assert_eq!(
        first,
        content(&open("c.db", vec![7; 32])),
        "from the template"
    );
}
