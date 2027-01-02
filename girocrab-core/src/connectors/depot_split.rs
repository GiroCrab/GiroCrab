//! A bank entry that is a cash account and a depot in one (HypoVereinsbank, #2997). The
//! connector delivers it as two accounts; what the one stored account held is shared out here.
use super::{FetchResult, account_selection};
use crate::{error::CoreResult, models::AccountKind, vault::Vault};
use rusqlite::{Connection, OptionalExtension, params};

/// The two halves of such an entry, as account references. The cash half keeps the
/// reference the entry had as one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotSplit {
    pub cash: String,
    pub depot: String,
}

/// The depot half is no new account: until the login knows it, it follows the cash half. Left
/// out when the user archived, deleted or switched that off, accepted when it is in use.
pub(super) fn follow_cash_half(
    db: &Connection,
    connection_id: i64,
    data: &mut FetchResult,
) -> CoreResult<()> {
    if data.depot_splits.is_empty() {
        return Ok(());
    }
    let skipped = account_selection::skipped_refs(db, connection_id)?;
    for split in data.depot_splits.clone() {
        if stored(db, connection_id, &split.depot)?
            || account_selection::has_choice(db, connection_id, &split.depot)?
        {
            continue;
        }
        if skipped.contains(&split.cash) {
            data.retain_accounts(|r| r != split.depot);
        } else if stored(db, connection_id, &split.cash)?
            && let Some(depot) = data.accounts.iter().find(|a| a.external_ref == split.depot)
        {
            account_selection::accept(db, connection_id, depot)?;
        }
    }
    Ok(())
}

/// Archived and deleted accounts count.
fn stored(db: &Connection, connection_id: i64, reference: &str) -> CoreResult<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE connection_id = ?1 AND external_ref = ?2)",
        params![connection_id, reference],
        |r| r.get(0),
    )?)
}

/// An account stored before the split becomes the cash account: holdings and value history go
/// to the depot. It is recognised by its holdings, by a depot kind nobody picked, so a kind
/// picked after the split stays (#2164), or as a cash account with a value history (one a vault
/// merge or an older version brought back: only depots get one). All of it in one fetch.
pub(super) fn share_out(tx: &Connection, connection_id: i64, data: &FetchResult) -> CoreResult<()> {
    for split in &data.depot_splits {
        let Some(acc) = data.accounts.iter().find(|a| a.external_ref == split.cash) else {
            continue;
        };
        let stored: Option<(i64, bool, bool, bool, bool)> = tx
            .query_row(
                "SELECT a.id, a.kind = 'brokerage', a.kind_ms > 0,
                        EXISTS (SELECT 1 FROM holdings h WHERE h.account_id = a.id),
                        EXISTS (SELECT 1 FROM depot_observations o WHERE o.account_id = a.id)
                   FROM accounts a
                  WHERE a.connection_id = ?1 AND a.external_ref = ?2
                    AND a.deleted_ms IS NULL AND a.archived_unix IS NULL",
                params![connection_id, split.cash],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((cash, is_depot, picked, has_holdings, has_history)) = stored else {
            continue;
        };
        let before_split = has_holdings || if is_depot { !picked } else { has_history };
        if !before_split {
            continue;
        }
        // also one the user archived or deleted: it is the same depot, its past belongs there
        let depot: Option<i64> = tx
            .query_row(
                "SELECT id FROM accounts WHERE connection_id = ?1 AND external_ref = ?2",
                params![connection_id, split.depot],
                |r| r.get(0),
            )
            .optional()?;
        let Some(depot) = depot else {
            continue;
        };
        if has_holdings {
            let depot_holds: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM holdings WHERE account_id = ?1)",
                [depot],
                |r| r.get(0),
            )?;
            if depot_holds {
                // read alone since: its positions are the newer ones, they take only the prices
                super::persist::take_purchase_prices(tx, cash, depot)?;
                tx.execute("DELETE FROM holdings WHERE account_id = ?1", [cash])?;
            } else {
                tx.execute(
                    "UPDATE holdings SET account_id = ?2 WHERE account_id = ?1",
                    params![cash, depot],
                )?;
            }
        }
        crate::depot_values::move_account(tx, cash, depot)?;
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
        // not read this time: what is stored is still the depot value, the cash balance is unknown
        if data.balances_unknown.contains(&split.cash) {
            tx.execute(
                "UPDATE accounts SET balance_cents = 0, balance_date = '', balance_unknown = 1
                  WHERE id = ?1",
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
        let id = login(&v, "one");
        (dir, v, id)
    }

    fn login(v: &Vault, name: &str) -> i64 {
        v.add_bank_connection_with_bank_code(KIND, "70020270".into(), "Bank".into(), name.into())
            .unwrap()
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
        let cash = stored(&v).remove(0);
        assert_eq!((cash.balance_cents, cash.balance_date.as_str()), (0, ""));
        assert!(cash.balance_unknown, "a 0 nobody reported is no balance");
        assert_eq!(stored(&v)[1].balance_cents, 5_000);
    }

    #[test]
    fn the_depot_is_not_held_back_when_another_login_has_it_too() {
        // the account was accepted before the split: one fetch splits it, whole
        let (_d, v, id) = open("girocrab-split-two-logins");
        let other = login(&v, "two");
        store_fetch(&v, KIND, id, as_one()).unwrap();
        let depot = account(NUMBER, "Depot", AccountKind::Brokerage, 5_000);
        store_fetch(&v, KIND, other, fetch(vec![depot], NUMBER)).unwrap();
        // the user takes it there as well
        assert!(v.connection_account_choices(other).unwrap()[0].pending);
        v.clone()
            .set_connection_account_choices(other, vec![NUMBER.into()])
            .unwrap();

        store_fetch(&v, KIND, id, as_two()).unwrap();
        let own: Vec<Account> = stored(&v)
            .into_iter()
            .filter(|a| a.connection_id == Some(id))
            .collect();
        assert_eq!(own.len(), 2);
        assert_eq!(own[0].kind, AccountKind::Checking);
        assert_eq!(v.list_holdings(own[1].id).unwrap().len(), 1);
        assert_eq!(history_days(&v, own[1].id), 1);
    }

    #[test]
    fn a_depot_accepted_without_the_cash_account_is_stored() {
        let (_d, v, id) = open("girocrab-split-depot-only");
        let other = login(&v, "two");
        store_fetch(&v, KIND, id, as_two()).unwrap();
        store_fetch(&v, KIND, other, as_two()).unwrap();
        let held_back = v.connection_account_choices(other).unwrap();
        assert!(held_back.len() == 2 && held_back.iter().all(|c| c.pending));
        v.clone()
            .set_connection_account_choices(other, vec![NUMBER.into()])
            .unwrap();

        store_fetch(&v, KIND, other, as_two()).unwrap();
        let mut own = stored(&v);
        own.retain(|a| a.connection_id == Some(other));
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].kind, AccountKind::Brokerage);
    }

    #[test]
    fn a_stored_purchase_price_survives_a_depot_that_was_read_first() {
        let (_d, v, id) = open("girocrab-split-price");
        let mut one = as_one();
        one.holdings[0].holding.purchase_price_cents = 800;
        store_fetch(&v, KIND, id, one).unwrap();
        // the depot came from another device and is refreshed alone: no purchase price
        let mut alone = as_two();
        alone.keep_only(NUMBER);
        store_fetch(&v, KIND, id, alone).unwrap();

        store_fetch(&v, KIND, id, as_two()).unwrap();
        let held = v.list_holdings(stored(&v)[1].id).unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].purchase_price_cents, 800);
    }

    #[test]
    fn a_depot_read_first_keeps_its_positions_when_the_next_read_fails() {
        let (_d, v, id) = open("girocrab-split-unread-depot");
        let mut one = as_one();
        one.holdings[0].holding.purchase_price_cents = 800;
        store_fetch(&v, KIND, id, one).unwrap();
        let mut alone = as_two();
        alone.holdings[0].holding.quantity = 7.0;
        alone.keep_only(NUMBER);
        store_fetch(&v, KIND, id, alone).unwrap();
        // no positions this time (HKWPD failed)
        let mut two = as_two();
        two.holdings.clear();

        store_fetch(&v, KIND, id, two).unwrap();
        assert!(v.list_holdings(stored(&v)[0].id).unwrap().is_empty());
        let held = v.list_holdings(stored(&v)[1].id).unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!((held[0].quantity, held[0].purchase_price_cents), (7.0, 800));
    }

    #[test]
    fn value_history_that_comes_back_to_the_cash_account_goes_on_to_the_depot() {
        // a vault merge with a device that has not split yet
        let (_d, v, id) = open("girocrab-split-merge");
        store_fetch(&v, KIND, id, as_one()).unwrap();
        store_fetch(&v, KIND, id, as_two()).unwrap();
        let (cash, depot) = (stored(&v)[0].id, stored(&v)[1].id);
        crate::depot_values::move_account(&v.db().unwrap(), depot, cash).unwrap();

        store_fetch(&v, KIND, id, as_two()).unwrap();
        let observed = |account: i64| -> i64 {
            v.db()
                .unwrap()
                .query_row(
                    "SELECT count(*) FROM depot_observations WHERE account_id = ?1",
                    [account],
                    |r| r.get(0),
                )
                .unwrap()
        };
        assert_eq!(observed(cash), 0);
        assert!(observed(depot) > 0);
        assert_eq!(stored(&v)[0].kind, AccountKind::Checking);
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
