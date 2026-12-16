//! What a stored document needs to travel between the devices of a vault (#2124): an
//! identity that is the same in every copy, the hash of its file, edit stamps and a
//! record of deleted ones. The merge itself is not part of this yet.

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::error::CoreResult;
use crate::schema::has_column;

/// A deleted document keeps its identity and its file's hash, not the file. `source_url`
/// stays too: it names the same bank document on a device that fetched it itself.
const TOMBSTONES: &str = "
CREATE TABLE IF NOT EXISTS document_tombstones (
    uuid           TEXT    PRIMARY KEY,
    content_sha256 TEXT    NOT NULL,
    source_url     TEXT    NOT NULL,
    deleted_ms     INTEGER NOT NULL
);";

pub(crate) fn content_sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Step 70. Documents from before get an identity derived from what two copies of a vault
/// share, so they are not doubled once both have migrated. Idempotent.
pub(crate) fn schema(conn: &Connection) -> CoreResult<()> {
    for (column, definition) in [
        ("uuid", "TEXT"),
        ("content_sha256", "TEXT NOT NULL DEFAULT ''"),
        // newest edit of booking, account, type and date wins; read status on its own
        ("updated_ms", "INTEGER NOT NULL DEFAULT 0"),
        ("seen_ms", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !has_column(conn, "main", "booking_documents", column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE booking_documents ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM booking_documents WHERE uuid IS NULL")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    // one file at a time: an archive can be far larger than what should sit in memory
    let mut read = conn
        .prepare("SELECT pdf_bytes, source_url, created_at FROM booking_documents WHERE id = ?1")?;
    let mut write =
        conn.prepare("UPDATE booking_documents SET uuid = ?2, content_sha256 = ?3 WHERE id = ?1")?;
    for id in ids {
        let (hash, source, created): (String, String, i64) = read.query_row([id], |r| {
            let bytes = r.get_ref(0)?.as_blob()?;
            Ok((content_sha256(bytes), r.get(1)?, r.get(2)?))
        })?;
        let uuid = crate::sync_merge::document_uuid_for_existing(id, &hash, &source, created);
        write.execute(params![id, uuid, hash])?;
    }
    conn.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS booking_documents_uuid ON booking_documents(uuid);
         CREATE INDEX IF NOT EXISTS booking_documents_hash ON booking_documents(content_sha256);
         -- what a merge compares, so an unchanged archive is not read through its files
         CREATE INDEX IF NOT EXISTS booking_documents_sync ON booking_documents(
             uuid, content_sha256, source_url, created_at, booking_id, account_id, doc_date,
             seen_at, updated_ms, seen_ms);",
    )?;
    conn.execute_batch(TOMBSTONES)?;
    Ok(())
}

/// Call before deleting a stored document.
pub(crate) fn record_deletion(conn: &Connection, doc_id: i64) -> CoreResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO document_tombstones(uuid, content_sha256, source_url, deleted_ms)
         SELECT uuid, content_sha256, source_url, ?2 FROM booking_documents
          WHERE id = ?1 AND uuid IS NOT NULL",
        params![doc_id, crate::dates::now_ms()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Vault;

    fn vault() -> (std::sync::Arc<Vault>, crate::test_support::TempDir) {
        let dir = crate::test_support::TempDir::new("girocrab-document-sync");
        let path = dir.join("v.db").to_string_lossy().to_string();
        (Vault::open(path, vec![5u8; 32]).unwrap(), dir)
    }

    fn add(v: &Vault, bytes: &[u8], source: &str) -> i64 {
        let db = v.db().unwrap();
        crate::documents::insert_doc(
            &db,
            None,
            None,
            "Beleg",
            "beleg",
            "application/pdf",
            "b.pdf",
            bytes,
            source,
            "",
        )
        .unwrap()
        .unwrap()
    }

    fn identity(v: &Vault, id: i64) -> (String, String) {
        let db = v.db().unwrap();
        db.query_row(
            "SELECT uuid, content_sha256 FROM booking_documents WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    #[test]
    fn a_new_document_has_its_own_identity_and_the_hash_of_its_file() {
        let (v, _dir) = vault();
        let (a, b) = (add(&v, b"same file", ""), add(&v, b"same file", ""));
        let (a, b) = (identity(&v, a), identity(&v, b));
        assert_ne!(a.0, b.0);
        assert_eq!(a.1, b.1);
        assert_eq!(a.1, content_sha256(b"same file"));
    }

    #[test]
    fn two_copies_of_an_older_vault_derive_the_same_identities() {
        let identities = || {
            let (v, _dir) = vault();
            let ids = [add(&v, b"one", "bank:1"), add(&v, b"two", "")];
            let db = v.db().unwrap();
            // as stored before step 70
            db.execute_batch(
                "UPDATE booking_documents SET uuid = NULL, content_sha256 = '', created_at = 1700000000",
            )
            .unwrap();
            schema(&db).unwrap();
            schema(&db).unwrap();
            drop(db);
            ids.map(|id| identity(&v, id))
        };
        let first = identities();
        assert_eq!(first, identities());
        assert_ne!(first[0].0, first[1].0);
        assert_eq!(first[1].1, content_sha256(b"two"));
    }

    #[test]
    fn deleting_a_document_keeps_its_identity_but_not_its_file() {
        let (v, _dir) = vault();
        let id = add(&v, b"gone", "bank:7");
        let (uuid, hash) = identity(&v, id);
        v.delete_document(id).unwrap();
        let db = v.db().unwrap();
        let stone: (String, String, String) = db
            .query_row(
                "SELECT uuid, content_sha256, source_url FROM document_tombstones",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(stone, (uuid, hash, "bank:7".to_string()));
        let left: i64 = db
            .query_row("SELECT count(*) FROM booking_documents", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }
}
