//! User note and checked mark of a booking: the only place that writes `note`, `note_ms`,
//! `checked` and `checked_ms` of a stored booking (`scripts/lint-sql-owners.sh` + `scripts/sql-owners.tsv`).
//!
//! Each value and its sync stamp belong together: writing a value without updating its stamp
//! loses the edit on merge, and copying from a retiring twin/hold without checking `*_ms = 0`
//! undoes a note the user cleared or a check mark the user removed.

use rusqlite::{Connection, params, params_from_iter};

use crate::error::CoreResult;

/// What a write does to `note_ms` or `checked_ms`, the stamp the sync compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditStamp {
    /// A user edit: always later than what it replaces (`next_version_stamp`), also with a slow clock.
    Edit,
    /// Initial or derived state: leaves the stored stamp untouched.
    Keep,
    /// Taken over from another copy or merge result.
    Exactly(i64),
}

/// Writes the note of one booking. Returns the number of rows updated: none for an edit to the
/// note it already has.
pub(crate) fn write_note(
    conn: &Connection,
    booking: i64,
    note: &str,
    stamp: EditStamp,
) -> CoreResult<usize> {
    let n = match stamp {
        EditStamp::Edit => conn
            .prepare_cached(
                "UPDATE transactions SET note = ?2, note_ms = next_version_stamp(note_ms)
                  WHERE id = ?1 AND note IS NOT ?2",
            )?
            .execute(params![booking, note])?,
        EditStamp::Keep => conn
            .prepare_cached("UPDATE transactions SET note = ?2 WHERE id = ?1")?
            .execute(params![booking, note])?,
        EditStamp::Exactly(ms) => conn
            .prepare_cached("UPDATE transactions SET note = ?2, note_ms = ?3 WHERE id = ?1")?
            .execute(params![booking, note, ms])?,
    };
    Ok(n)
}

/// Writes the checked flag of one booking. Returns the number of rows updated.
pub(crate) fn write_checked(
    conn: &Connection,
    booking: i64,
    checked: bool,
    stamp: EditStamp,
) -> CoreResult<usize> {
    let flag = i64::from(checked);
    let n = match stamp {
        EditStamp::Edit => conn
            .prepare_cached(
                "UPDATE transactions SET checked = ?2, checked_ms = next_version_stamp(checked_ms) WHERE id = ?1",
            )?
            .execute(params![booking, flag])?,
        EditStamp::Keep => conn
            .prepare_cached("UPDATE transactions SET checked = ?2 WHERE id = ?1")?
            .execute(params![booking, flag])?,
        EditStamp::Exactly(ms) => conn
            .prepare_cached("UPDATE transactions SET checked = ?2, checked_ms = ?3 WHERE id = ?1")?
            .execute(params![booking, flag, ms])?,
    };
    Ok(n)
}

/// Sets the checked flag on many bookings as a user edit (`next_version_stamp`).
pub(crate) fn write_checked_many(conn: &Connection, ids: &[i64], checked: bool) -> CoreResult<()> {
    let flag = i64::from(checked);
    for chunk in ids.chunks(500) {
        let ph = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "UPDATE transactions SET checked = ?1, checked_ms = next_version_stamp(checked_ms)
              WHERE id IN ({ph})"
        );
        conn.execute(
            &sql,
            params_from_iter(std::iter::once(flag).chain(chunk.iter().copied())),
        )?;
    }
    Ok(())
}

/// `to`, a newer row of the same booking, takes the note of `from` unless the user already decided
/// on `to`: wrote a note or cleared it. The note keeps the time it was entered, also 0: the time of
/// the copy would beat an edit another device made before it.
///
/// `also_cleared`: a note the user cleared on `from` counts too, so that it stays cleared when an
/// older copy of it comes back from another device.
pub(crate) fn take_note_if_untouched(
    conn: &Connection,
    from: i64,
    to: i64,
    also_cleared: bool,
) -> CoreResult<()> {
    conn.prepare_cached(
        "UPDATE transactions SET note = s.note, note_ms = s.note_ms
           FROM (SELECT note, note_ms FROM transactions WHERE id = ?1) AS s
          WHERE transactions.id = ?2
            AND trim(transactions.note) = '' AND transactions.note_ms = 0
            AND (trim(s.note) <> '' OR (?3 AND s.note_ms <> 0))",
    )?
    .execute(rusqlite::params![from, to, also_cleared])?;
    Ok(())
}

/// As [`take_note_if_untouched`], for the check mark: one the user removed on `to` stays removed.
pub(crate) fn take_checked_if_untouched(conn: &Connection, from: i64, to: i64) -> CoreResult<()> {
    conn.prepare_cached(
        "UPDATE transactions SET checked = 1, checked_ms = s.checked_ms
           FROM (SELECT checked, checked_ms FROM transactions WHERE id = ?1) AS s
          WHERE transactions.id = ?2
            AND transactions.checked = 0 AND transactions.checked_ms = 0
            AND s.checked = 1",
    )?
    .execute([from, to])?;
    Ok(())
}

/// Reverts an Advanzia hold-copied note (`note_ms = -1`) on a disputed posting.
pub(crate) fn clear_copied_note(conn: &Connection, posting: i64) -> CoreResult<()> {
    conn.prepare_cached(
        "UPDATE transactions SET note = '', note_ms = 0 WHERE id = ?1 AND note_ms = -1",
    )?
    .execute([posting])?;
    Ok(())
}

/// Copies a note from an Advanzia hold onto its matched posting with sentinel stamp `note_ms = -1`,
/// unless the user already edited or cleared the posting's note.
pub(crate) fn write_copied_note(conn: &Connection, posting: i64, note: &str) -> CoreResult<()> {
    conn.prepare_cached(
        "UPDATE transactions SET note = ?2, note_ms = -1
          WHERE id = ?1 AND deleted_ms IS NULL
            AND (note_ms = -1 OR (note_ms = 0 AND note = ''))
            AND (note IS NOT ?2 OR note_ms = 0)",
    )?
    .execute(params![posting, note])?;
    Ok(())
}

/// One-time migration for Advanzia hold-matched notes (`connectors::advanzia::matches`).
pub(crate) fn mark_advanzia_copied_notes_migration(conn: &Connection) -> CoreResult<()> {
    conn.execute(
        "UPDATE transactions SET note_ms = -1
          WHERE note_ms = 0 AND note <> ''
            AND EXISTS (SELECT 1 FROM advanzia_hold_matches m
                         WHERE m.posting_id = transactions.id AND m.note = transactions.note)",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (
        crate::test_support::TempDir,
        std::sync::Arc<crate::vault::Vault>,
    ) {
        let (dir, v) = crate::test_support::open("booking-edits");
        let db = v.db().unwrap();
        db.execute_batch(
            "INSERT INTO account_groups(id, name) VALUES (900, 'G');
             INSERT INTO accounts(id, group_id, external_ref, name, kind) VALUES (900, 900, 'a', 'A', 'checking');
             INSERT INTO transactions(id, account_id, external_id, booking_date, amount_cents)
             VALUES (901, 900, 'from', '2026-11-03', -100),
                    (902, 900, 'to',   '2026-11-04', -100);",
        )
        .unwrap();
        drop(db);
        (dir, v)
    }

    #[test]
    fn write_note_and_checked_respect_stamp_modes_and_slow_clock() {
        let (_dir, v) = setup();
        let db = v.db().unwrap();
        let ahead = crate::dates::now_ms() + 1_000_000;

        write_note(&db, 901, "peer", EditStamp::Exactly(ahead)).unwrap();
        write_note(&db, 901, "mine", EditStamp::Edit).unwrap();
        let (note, note_ms): (String, i64) = db
            .query_row(
                "SELECT note, note_ms FROM transactions WHERE id = 901",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((note.as_str(), note_ms), ("mine", ahead + 1));

        write_checked(&db, 901, true, EditStamp::Exactly(ahead)).unwrap();
        write_checked(&db, 901, false, EditStamp::Edit).unwrap();
        let (checked, checked_ms): (i64, i64) = db
            .query_row(
                "SELECT checked, checked_ms FROM transactions WHERE id = 901",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((checked, checked_ms), (0, ahead + 1));
    }

    #[test]
    fn handover_copies_untouched_edits_but_respects_user_clear_and_uncheck() {
        let (_dir, v) = setup();
        let db = v.db().unwrap();
        write_note(&db, 901, "Hold-Notiz", EditStamp::Edit).unwrap();
        write_checked(&db, 901, true, EditStamp::Edit).unwrap();

        // Untouched target receives both note and checked
        take_note_if_untouched(&db, 901, 902, false).unwrap();
        take_checked_if_untouched(&db, 901, 902).unwrap();

        // User clears note and unchecks target -> stamps become > 0
        write_note(&db, 902, "", EditStamp::Edit).unwrap();
        write_checked(&db, 902, false, EditStamp::Edit).unwrap();

        take_note_if_untouched(&db, 901, 902, false).unwrap();
        take_checked_if_untouched(&db, 901, 902).unwrap();

        let (note, checked): (String, i64) = db
            .query_row(
                "SELECT note, checked FROM transactions WHERE id = 902",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((note.as_str(), checked), ("", 0));
    }

    #[test]
    fn a_copy_never_beats_an_edit_made_on_another_device() {
        let (dir, a) = setup();
        write_note(&a.db().unwrap(), 901, "Importiert", EditStamp::Keep).unwrap();
        write_checked(&a.db().unwrap(), 901, true, EditStamp::Keep).unwrap();
        let other = dir.join("other.db").to_string_lossy().into_owned();
        a.write_snapshot(other.clone()).unwrap();
        let b = crate::vault::Vault::open(other.clone(), vec![9u8; 32]).unwrap();
        b.update_transaction_note(902, "Von Hand".into()).unwrap();
        b.set_transaction_checked(902, true).unwrap();
        b.set_transaction_checked(902, false).unwrap();
        {
            let db = a.db().unwrap();
            take_note_if_untouched(&db, 901, 902, false).unwrap();
            take_checked_if_untouched(&db, 901, 902).unwrap();
        }
        a.merge_other_vault(other, vec![9u8; 32]).unwrap();
        let kept: (String, bool) = a
            .db()
            .unwrap()
            .query_row(
                "SELECT note, checked FROM transactions WHERE id = 902",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept, ("Von Hand".into(), false));
    }
}
