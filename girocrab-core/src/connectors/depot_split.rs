//! A bank entry that is a cash account and a depot in one (HypoVereinsbank, #2997). The
//! connector delivers it as two accounts; what the one stored account held is shared out here.
use super::FetchResult;
use crate::{error::CoreResult, models::AccountKind, vault::Vault};
use rusqlite::{Connection, OptionalExtension, params};

/// The two halves of such an entry, as account references. The cash half keeps the
/// reference the entry had as one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotSplit {
    pub cash: String,
    pub depot: String,
}

/// An entry the user archived, deleted or switched off does not come back as its depot half.
pub(super) fn leave_out_skipped(
    db: &Connection,
    connection_id: i64,
    data: &mut FetchResult,
) -> CoreResult<()> {
    if data.depot_splits.is_empty() {
        return Ok(());
    }
    let skipped = super::account_selection::skipped_refs(db, connection_id)?;
    for split in data.depot_splits.clone() {
        let known: bool = db.query_row(
            // includes soft-deleted rows
            "SELECT EXISTS (SELECT 1 FROM accounts WHERE connection_id = ?1 AND external_ref = ?2)",
            params![connection_id, split.depot],
            |r| r.get(0),
        )?;
        if !known && skipped.contains(&split.cash) {
            data.retain_accounts(|r| r != split.depot);
        }
    }
    Ok(())
}

/// An account stored before the split becomes the cash account: holdings, trades and value
/// history go to the depot. It is recognised by its holdings, or by a depot kind nobody
/// picked, so a kind picked after the split stays (#2164).
pub(super) fn share_out(tx: &Connection, connection_id: i64, data: &FetchResult) -> CoreResult<()> {
    for split in &data.depot_splits {
        let Some(acc) = data.accounts.iter().find(|a| a.external_ref == split.cash) else {
            continue;
        };
        let stored: Option<(i64, bool, bool, bool)> = tx
            .query_row(
                "SELECT a.id, a.kind = 'brokerage', a.kind_ms > 0,
                        EXISTS (SELECT 1 FROM holdings h WHERE h.account_id = a.id)
                   FROM accounts a
                  WHERE a.connection_id = ?1 AND a.external_ref = ?2
                    AND a.deleted_ms IS NULL AND a.archived_unix IS NULL",
                params![connection_id, split.cash],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((cash, is_depot, picked, has_holdings)) = stored else {
            continue;
        };
        if !has_holdings && (!is_depot || picked) {
            continue;
        }
        // none while the user has not accepted it yet: what it gets waits for the next fetch
        let depot: Option<i64> = tx
            .query_row(
                "SELECT id FROM accounts
                  WHERE connection_id = ?1 AND external_ref = ?2 AND deleted_ms IS NULL",
                params![connection_id, split.depot],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(depot) = depot {
            // positions the depot already has (synced from another device) are the newer ones
            tx.execute(
                "DELETE FROM holdings WHERE account_id = ?1
                    AND EXISTS (SELECT 1 FROM holdings WHERE account_id = ?2)",
                params![cash, depot],
            )?;
            tx.execute(
                "UPDATE holdings SET account_id = ?2 WHERE account_id = ?1",
                params![cash, depot],
            )?;
            tx.execute(
                "UPDATE OR IGNORE security_transactions SET account_id = ?2 WHERE account_id = ?1",
                params![cash, depot],
            )?;
            crate::depot_values::move_account(tx, cash, depot)?;
        }
        if is_depot {
            // a picked kind is stamped again, or the old one would come back from other devices
            Vault::apply_account_kind(tx, cash, AccountKind::Checking, (!picked).then_some(0))?;
        }
        tx.execute(
            "UPDATE accounts SET name = CASE WHEN name_ms > 0 THEN name ELSE ?2 END,
                    sf_symbol = CASE WHEN symbol_ms > 0 OR kind <> 'checking' THEN sf_symbol ELSE ?3 END
              WHERE id = ?1",
            params![cash, acc.name, AccountKind::Checking.sf_symbol()],
        )?;
        // not read this time: what is stored is still the depot value
        if data.balances_unknown.contains(&split.cash) {
            tx.execute(
                "UPDATE accounts SET balance_cents = 0 WHERE id = ?1",
                [cash],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::{RemoteAccount, RemoteHolding, RemoteTransaction, store_fetch};
    use crate::models::{Account, ConnectorKind, Holding};

    const KIND: ConnectorKind = ConnectorKind::FinTsGeneric;
    const IBAN: &str = "DE89370400440532013000";
    const NUMBER: &str = "0532013000";

    fn open(name: &str) -> (crate::test_support::TempDir, std::sync::Arc<Vault>, i64) {
        let dir = crate::test_support::TempDir::new(name);
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = Vault::open(path, vec![7u8; 32]).unwrap();
        let id = v
            .add_bank_connection(KIND, "user".into(), "Bank".into())
            .unwrap();
        (dir, v, id)
    }

    fn account(reference: &str, name: &str, kind: AccountKind, cents: i64) -> RemoteAccount {
        RemoteAccount {
            external_ref: reference.into(),
            name: name.into(),
            owner: String::new(),
            iban: if reference == IBAN {
                IBAN.into()
            } else {
                String::new()
            },
            account_number: NUMBER.into(),
            currency: "EUR".into(),
            kind,
            balance_cents: cents,
            balance_date: "2026-12-15".into(),
        }
    }

    /// Position, worth 50 EUR, and booking of one fetch.
    fn fetch(accounts: Vec<RemoteAccount>, depot: &str) -> FetchResult {
        FetchResult {
            balances_reported: accounts.iter().map(|a| a.external_ref.clone()).collect(),
            accounts,
            holdings: vec![RemoteHolding {
                account_ref: depot.into(),
                holding: Holding {
                    isin: "DE0000000001".into(),
                    name: "Beispiel".into(),
                    quantity: 5.0,
                    value_cents: 5_000,
                    currency: "EUR".into(),
                    ..Default::default()
                },
                classification: Default::default(),
                direct_crypto: false,
            }],
            transactions: vec![RemoteTransaction {
                account_ref: IBAN.into(),
                external_id: "b1".into(),
                booking_date: "2026-12-14".into(),
                currency: "EUR".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// Up to now: one depot with the bookings and the depot value.
    fn as_one() -> FetchResult {
        let depot = account(IBAN, "Depot", AccountKind::Brokerage, 5_000);
        fetch(vec![depot], IBAN)
    }

    fn as_two() -> FetchResult {
        let cash = account(IBAN, "Verrechnungskonto", AccountKind::Checking, 123_456);
        let depot = account(NUMBER, "Depot", AccountKind::Brokerage, 5_000);
        FetchResult {
            depot_splits: vec![DepotSplit {
                cash: IBAN.into(),
                depot: NUMBER.into(),
            }],
            ..fetch(vec![cash, depot], NUMBER)
        }
    }

    /// The live accounts, the cash account first.
    fn stored(v: &Vault) -> Vec<Account> {
        let mut all = v.list_accounts().unwrap();
        all.sort_by_key(|a| a.iban.is_empty());
        all
    }

    fn history_days(v: &Vault, account: i64) -> i64 {
        v.db()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM depot_values WHERE account_id = ?1",
                [account],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn the_stored_account_becomes_the_cash_account_and_the_depot_takes_its_holdings() {
        let (_d, v, id) = open("girocrab-split");
        store_fetch(&v, KIND, id, as_one()).unwrap();
        let before = stored(&v).remove(0);
        assert_eq!(history_days(&v, before.id), 1);

        store_fetch(&v, KIND, id, as_two()).unwrap();
        let all = stored(&v);
        assert_eq!(all.len(), 2);
        let (cash, depot) = (&all[0], &all[1]);
        // the same account as before, with its booking
        assert_eq!((cash.id, cash.transaction_count), (before.id, 1));
        assert_eq!(cash.kind, AccountKind::Checking);
        assert_eq!(cash.balance_cents, 123_456);
        assert_eq!(cash.name, "Verrechnungskonto");
        assert!(v.list_holdings(cash.id).unwrap().is_empty());
        assert_eq!(history_days(&v, cash.id), 0);
        assert_eq!(depot.kind, AccountKind::Brokerage);
        assert_eq!((depot.balance_cents, depot.transaction_count), (5_000, 0));
        assert_eq!(v.list_holdings(depot.id).unwrap().len(), 1);
        assert_eq!(history_days(&v, depot.id), 1);
    }

    #[test]
    fn a_name_and_a_later_kind_of_the_user_stay() {
        let (_d, v, id) = open("girocrab-split-picked");
        store_fetch(&v, KIND, id, as_one()).unwrap();
        let cash = stored(&v)[0].id;
        v.rename_account(cash, "Mein Konto".into()).unwrap();
        // picked while the account was both: it is the depot no longer
        v.set_account_kind(cash, AccountKind::Checking).unwrap();
        v.set_account_kind(cash, AccountKind::Brokerage).unwrap();

        store_fetch(&v, KIND, id, as_two()).unwrap();
        assert_eq!(stored(&v)[0].name, "Mein Konto");
        assert_eq!(stored(&v)[0].kind, AccountKind::Checking);

        v.set_account_kind(cash, AccountKind::Brokerage).unwrap();
        store_fetch(&v, KIND, id, as_two()).unwrap();
        assert_eq!(stored(&v)[0].kind, AccountKind::Brokerage);
    }

    #[test]
    fn an_unread_cash_balance_does_not_keep_the_depot_value() {
        let (_d, v, id) = open("girocrab-split-unread");
        store_fetch(&v, KIND, id, as_one()).unwrap();
        let mut two = as_two();
        two.accounts[0].balance_cents = 0;
        two.balances_reported.retain(|r| r != IBAN);
        two.balances_unknown.push(IBAN.into());
        store_fetch(&v, KIND, id, two).unwrap();
        assert_eq!(stored(&v)[0].balance_cents, 0);
        assert_eq!(stored(&v)[1].balance_cents, 5_000);
    }

    #[test]
    fn an_archived_account_does_not_come_back_as_its_depot() {
        let (_d, v, id) = open("girocrab-split-archived");
        store_fetch(&v, KIND, id, as_one()).unwrap();
        v.set_account_archived(stored(&v)[0].id, true).unwrap();
        store_fetch(&v, KIND, id, as_two()).unwrap();
        assert_eq!(stored(&v).len(), 1);
    }
}
