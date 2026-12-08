//! Test-only: temp paths that vanish with the test.
//!
//! libtest runs every test on its own thread, so a directory owned by the
//! thread is removed (database, `-wal`, `-shm`, `.lock` and all) when the test
//! ends, also after a failed assert.

use std::path::PathBuf;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

thread_local! {
    static DIR: Dir = {
        let dir = std::env::temp_dir()
            .join("girocrab-win-tests")
            .join(format!("{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        Dir(dir)
    };
}

/// `name` inside the current test thread's directory.
pub fn path(name: &str) -> PathBuf {
    DIR.with(|d| d.0.join(name))
}
