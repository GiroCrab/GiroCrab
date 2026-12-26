//! The first databases of a process may be opened on several threads at once.
//!
//! SQLite counted as ready before SQLCipher had set itself up, so a second thread could fail with
//! "An error occurred with PRAGMA key". `.cargo/config.toml` builds SQLCipher with
//! `SQLITE_EXTRA_INIT_MUTEXED`, which closes that gap. Only the first moment of a process counts,
//! so this test has a file (and with it a process) of its own.

use std::sync::{Arc, Barrier};

use rusqlite::Connection;

#[test]
fn the_first_databases_can_be_opened_at_the_same_time() {
    const THREADS: usize = 16;
    let start = Arc::new(Barrier::new(THREADS));
    let threads: Vec<_> = (0..THREADS)
        .map(|_| {
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                let key = format!("PRAGMA key = \"x'{}'\";", "07".repeat(32));
                Connection::open_in_memory()?.execute_batch(&key)
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap().unwrap();
    }
}
