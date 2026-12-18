//! Accounts: the account list (UPD merged with HKSPA), balances (HKSAL), depot
//! holdings (HKWPD) and the KTI/KTV account references of account-bound
//! requests.

use std::collections::HashSet;

use super::syntax::{SegmentBuilder, escape};
use super::{CONSORSBANK_BLZ, COUNTRY, FinTsConnector, SepaAccount, UpdAccount, fints_date, mt535};
use crate::connectors::depot_split::DepotSplit;
use crate::connectors::{ConnectContext, today};
use crate::error::{CoreError, CoreResult};
use crate::i18n::{tr, trf};
use crate::iban::normalize_iban;
use crate::models::AccountKind;
use crate::money::{cents, decimal};

/// Why a depot fetch ended without any holdings statement: what the bank said instead.
pub(super) fn no_holdings_message(codes: &[String]) -> String {
    if codes.is_empty() {
        return tr("Die Bank hat keinen Depotbestand geliefert.").to_string();
    }
    trf(
        "Die Bank hat keinen Depotbestand geliefert ({0}).",
        &[&codes.join("; ")],
    )
}

pub(super) fn kind_from_code(code: u32) -> AccountKind {
    // FinTS Kontoart: 1-9 Kontokorrent, 10-19 Sparkonto, 20-29 Festgeld,
    // 30-39 Depot, 40-49 Darlehen, 50-59 Kreditkarte, 60-69 Fonds-Depot,
    // 70-79 Bausparvertrag, 80-89 Versicherung, 90-99 Sonstige
    match code {
        10..=29 => AccountKind::Savings,
        70..=79 => AccountKind::BuildingSavings,
        30..=39 | 60..=69 => AccountKind::Brokerage,
        40..=49 => AccountKind::Loan,
        50..=59 => AccountKind::CreditCard,
        _ => AccountKind::Checking,
    }
}

/// Kind of an account the bank serves through HKKKU/DKKKU. comdirect reports its
/// credit cards with Kontoart 1 (#807), so a Kontokorrent becomes a credit card –
/// unless a name marks a debit card ("Mastercard direkt", "Visa Debit",
/// "Debitkarte"): its bookings leave the Girokonto right away, so it has no open
/// amount of its own (#967).
pub(super) fn card_account_kind(kind: AccountKind, names: &[&str]) -> AccountKind {
    let debit = names.iter().any(|n| {
        let n = n.to_lowercase();
        n.contains("debit") || n.contains("mastercard direkt")
    });
    if kind == AccountKind::Checking && !debit {
        AccountKind::CreditCard
    } else {
        kind
    }
}

/// Balance of an account the bank serves through HKKKU/DKKKU, `kind` as
/// [`card_account_kind`] returned it. A card that stays a Kontokorrent is a debit card:
/// its bookings are already in the Girokonto's balance, so the amount the bank names for
/// the card would count twice in the overview and the totals. It is 0, also when nothing
/// was read (a balance stored while it was led as a credit card must not stay, #967).
pub(super) fn card_balance(kind: AccountKind, bank: Option<i64>) -> Option<i64> {
    if kind == AccountKind::Checking {
        Some(0)
    } else {
        bank
    }
}

/// Accounts from the UPD (HIUPD) merged with the SEPA account list (HISPA), which adds
/// BIC and IBAN. Returns (account, upd); HISPA accounts missing from the UPD follow
/// with `None`. `blz` fills in a bank code the UPD leaves empty.
///
/// An account with an IBAN of its own is paired by that IBAN first. An account without
/// one may take the IBAN of a HISPA entry with the same account number, but never an
/// IBAN that another UPD account carries itself or that an earlier account already
/// took: comdirect reports its depot (no IBAN) with the account number of the
/// Girokonto, and the depot then shared the Girokonto's key – one account with the
/// positions and the depot value as balance (#805).
pub(super) fn merge_upd_with_sepa(
    upd: &[UpdAccount],
    sepa: Vec<SepaAccount>,
    blz: &str,
) -> Vec<(SepaAccount, Option<UpdAccount>)> {
    // IBANs the bank assigns to UPD accounts themselves: never handed to another one.
    let mut claimed: HashSet<String> = upd
        .iter()
        .filter(|u| !u.iban.is_empty())
        .map(|u| u.iban.clone())
        .collect();
    let mut out: Vec<(SepaAccount, Option<UpdAccount>)> = Vec::new();
    for u in upd {
        // Only accounts of this bank with at least one usable transaction
        let usable = ["HKSAL", "HKCAZ", "HKKAZ", "HKWPD", "HKKKU", "DKKKU"]
            .iter()
            .any(|t| u.allows(t));
        if crate::depot_debug::enabled() {
            let mut allowed: Vec<&str> = u.allowed.iter().map(String::as_str).collect();
            allowed.sort_unstable();
            crate::depot_debug::log(&format!(
                "fints UPD account: kind_code={} has_iban={} usable={usable} allowed=[{}]",
                u.kind_code,
                !u.iban.is_empty(),
                allowed.join(",")
            ));
        }
        if !usable {
            continue;
        }
        let by_iban = sepa.iter().find(|s| !u.iban.is_empty() && s.iban == u.iban);
        let s = by_iban.or_else(|| {
            sepa.iter().find(|s| {
                !u.account_number.is_empty()
                    && s.account_number == u.account_number
                    && !claimed.contains(&s.iban)
            })
        });
        let iban = s.map(|s| s.iban.clone()).unwrap_or_else(|| u.iban.clone());
        if !iban.is_empty() {
            claimed.insert(iban.clone());
        }
        let acc = SepaAccount {
            iban,
            bic: s.map(|s| s.bic.clone()).unwrap_or_default(),
            account_number: u.account_number.clone(),
            sub_account: u.sub_account.clone(),
            blz: if u.blz.is_empty() {
                blz.to_string()
            } else {
                u.blz.clone()
            },
            full_kti: false,
        };
        out.push((acc, Some(u.clone())));
    }
    for s in sepa {
        if !out.iter().any(|(a, _)| a.iban == s.iban) {
            out.push((s, None));
        }
    }
    if crate::depot_debug::enabled() {
        let mut labels: Vec<String> = out.iter().map(|(a, _)| account_label(a)).collect();
        labels.sort_unstable();
        let before = labels.len();
        labels.dedup();
        if labels.len() != before {
            crate::depot_debug::log(&format!(
                "fints accounts: {} of {before} share a key with another account",
                before - labels.len()
            ));
        }
    }
    out
}

/// Splits each UPD entry that is cash account and depot in one into the two: HypoVereinsbank
/// lists both under one number, with one IBAN, a Kontokorrent Kontoart, the bookings and HKWPD
/// (#2997). The cash account keeps the IBAN. The depot gets the number as its key, as where the
/// bank lists it without an IBAN (comdirect, #805). Runs on the merged list: the depot takes no
/// IBAN of the SEPA list.
fn split_cash_and_depot(
    accounts: Vec<(SepaAccount, Option<UpdAccount>)>,
) -> (Vec<(SepaAccount, Option<UpdAccount>)>, Vec<DepotSplit>) {
    let mut out = Vec::new();
    let mut splits = Vec::new();
    for (acc, upd) in &accounts {
        let Some(u) = upd else {
            out.push((acc.clone(), None));
            continue;
        };
        let explicit = |tx: &str| u.allowed.contains(tx);
        // another entry under this number: the bank lists the depot itself
        let alone = accounts
            .iter()
            .filter_map(|(_, o)| o.as_ref())
            .filter(|o| o.account_number == u.account_number)
            .count()
            == 1;
        let both = !u.iban.is_empty()
            && !u.account_number.is_empty()
            && kind_from_code(u.kind_code) == AccountKind::Checking
            && u.product.to_lowercase().contains("depot")
            && explicit("HKWPD")
            && (explicit("HKCAZ") || explicit("HKKAZ"));
        if !both || !alone {
            out.push((acc.clone(), upd.clone()));
            continue;
        }
        let mut cash = u.clone();
        cash.allowed.remove("HKWPD");
        // not two accounts of the same name
        if cash.product.trim().eq_ignore_ascii_case("depot") {
            cash.product = "Verrechnungskonto".into();
        }
        splits.push(DepotSplit {
            cash: u.iban.clone(),
            depot: number_label(&u.account_number, &u.sub_account),
        });
        out.push((acc.clone(), Some(cash)));
        let depot = SepaAccount {
            iban: String::new(),
            bic: String::new(),
            ..acc.clone()
        };
        out.push((
            depot,
            Some(UpdAccount {
                iban: String::new(),
                kind_code: 30,
                product: String::new(),
                allowed: HashSet::from(["HKWPD".to_string()]),
                ..u.clone()
            }),
        ));
    }
    (out, splits)
}

/// Stable per-account key (`external_ref`). Loans (Darlehen) have no IBAN and often share
/// one account number, distinguished only by the Unterkontomerkmal – it must be part of
/// the key, otherwise every sub-account collapses into one account with all bookings.
pub(super) fn account_label(acc: &SepaAccount) -> String {
    if !acc.iban.is_empty() {
        acc.iban.clone()
    } else {
        number_label(&acc.account_number, &acc.sub_account)
    }
}

fn number_label(number: &str, sub_account: &str) -> String {
    if sub_account.is_empty() {
        number.to_string()
    } else {
        format!("{number}-{sub_account}")
    }
}

pub(super) struct AccountList {
    pub(super) accounts: Vec<(SepaAccount, Option<UpdAccount>)>,
    pub(super) error: Option<String>,
    /// A current list from both sources without continuation or warnings.
    pub(super) complete: bool,
    pub(super) splits: Vec<DepotSplit>,
}

impl FinTsConnector {
    /// Accounts from UPD merged with HKSPA (BIC/IBAN) as (account, upd), and why
    /// HKSPA failed, if it did: whether that matters is the caller's to judge.
    pub(super) async fn account_list(&mut self, ctx: &ConnectContext) -> AccountList {
        let mut error = None;
        let mut complete = false;
        let mut sepa: Vec<SepaAccount> = Vec::new();
        if self.bank_supports("HKSPA") {
            let v = self.version("HKSPA");
            match self
                .request(ctx, "HKSPA", SegmentBuilder::new("HKSPA", 3, v).build())
                .await
            {
                Ok(reply) => {
                    // An UPD fallback is enough to fetch known accounts, but it
                    // cannot confirm that an account has disappeared. A partial
                    // HKSPA response can still contain usable HISPA entries.
                    complete = !self.upd.is_empty()
                        && reply.first("HISPA").is_some()
                        && !reply
                            .codes
                            .iter()
                            .any(|(code, ..)| code.starts_with(['3', '9']));
                    for hispa in reply.all("HISPA") {
                        for el in hispa.elements.iter().skip(1) {
                            let t = |i: usize| {
                                el.get(i).map(|v| v.text().to_string()).unwrap_or_default()
                            };
                            if !t(1).is_empty() {
                                sepa.push(SepaAccount {
                                    iban: t(1),
                                    bic: t(2),
                                    account_number: t(3),
                                    sub_account: t(4),
                                    blz: t(6),
                                    full_kti: false,
                                });
                            } else {
                                complete = false;
                            }
                        }
                    }
                    complete &= !sepa.is_empty();
                }
                Err(e) => error = Some(trf("Kontenliste (HKSPA) – {0}", &[&e])),
            }
        }
        let accounts = merge_upd_with_sepa(&self.upd, sepa, &self.blz);
        let (mut accounts, splits) = if self.bank_supports("HKWPD") {
            split_cash_and_depot(accounts)
        } else {
            (accounts, Vec::new())
        };
        // Postbank (which also serves accounts of other banks of the group, BIC DEUT…, behind
        // the one login), norisbank and Deutsche Bank: the login's server decides, not the
        // account's BIC.
        if needs_full_kti(&self.url) {
            for (acc, _) in &mut accounts {
                acc.full_kti = true;
            }
        }
        AccountList {
            accounts,
            error,
            complete,
            splits,
        }
    }

    /// The order's source account from the bank's account list. `None` when the
    /// UPD does not allow `seg_id` for it; the caller words that refusal.
    pub(super) async fn source_account(
        &mut self,
        ctx: &ConnectContext,
        iban: &str,
        seg_id: &str,
    ) -> CoreResult<Option<SepaAccount>> {
        let AccountList {
            accounts, error, ..
        } = self.account_list(ctx).await;
        let want = normalize_iban(iban);
        let Some((acc, upd)) = accounts
            .into_iter()
            .find(|(a, _)| normalize_iban(&a.iban) == want)
        else {
            // A failed HKSPA is the likely reason the account is missing.
            let reason = error.map(|e| format!(" ({e})")).unwrap_or_default();
            return Err(CoreError::NotFound {
                what: trf("Konto {0} bei der Bank{1}", &[&iban, &reason]),
            });
        };
        Ok(upd.is_none_or(|u| u.allows(seg_id)).then_some(acc))
    }

    /// #1513: a transfer to another account of this login from a source whose
    /// UPD refuses HKCCS but lists HKCUM (typical for savings accounts) goes
    /// out as SEPA-Umbuchung. Only an explicit UPD entry counts.
    pub(super) fn is_upd_internal_transfer(&self, source_iban: &str, recipient_iban: &str) -> bool {
        let find = |iban: &str| {
            let want = normalize_iban(iban);
            self.upd.iter().find(|u| normalize_iban(&u.iban) == want)
        };
        let (Some(src), Some(_)) = (find(source_iban), find(recipient_iban)) else {
            return false;
        };
        !src.allows("HKCCS") && src.allowed.contains("HKCUM")
    }

    pub(super) async fn balance(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
    ) -> CoreResult<Option<(i64, String, String)>> {
        let v = self.version("HKSAL");
        let acct = if v >= 7 {
            Self::kti(acc)
        } else {
            Self::ktv(acc)
        };
        let r = self
            .request(
                ctx,
                "HKSAL",
                SegmentBuilder::new("HKSAL", 3, v)
                    .raw(&acct)
                    .raw("N")
                    .build(),
            )
            .await?;
        Ok(r.first("HISAL").and_then(|s| {
            // element 4: booked balance  C|D : amount : currency : date
            let c = decimal(s.get(4, 1), ',').and_then(cents)?;
            let sign = if s.get(4, 0) == "D" { -1 } else { 1 };
            let cur = if s.get(4, 2).is_empty() {
                "EUR".to_string()
            } else {
                s.get(4, 2).to_string()
            };
            let d = s.get(4, 3);
            let date = fints_date(d).unwrap_or_else(today);
            Some((sign * c, cur, date))
        }))
    }

    /// HKWPD: holdings statement of a depot (MT535), all pages.
    pub(super) async fn holdings(
        &mut self,
        ctx: &ConnectContext,
        acc: &SepaAccount,
    ) -> CoreResult<mt535::Statement> {
        let v = self.version("HKWPD");
        let mut data = Vec::<u8>::new();
        let mut touchdown: Option<String> = None;
        let mut seen_codes: Vec<String> = Vec::new();
        // bytes of holdings statements received; the CRLF separators below do not count
        let mut payload_len = 0usize;
        crate::depot_debug::log(&format!(
            "fints HKWPD: bpd HIWPDS versions={:?} (bank_supports={}), sending v{v} with KTV",
            self.st.versions.get("HKWPD"),
            self.bank_supports("HKWPD")
        ));
        for page in 0..20 {
            let r = match self
                .request(ctx, "HKWPD", Self::hkwpd(v, acc, touchdown.as_deref()))
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    crate::depot_debug::log(&format!(
                        "fints HKWPD page {page}: request error (kind of error only): {}",
                        e.to_string().chars().take(4).collect::<String>()
                    ));
                    return Err(e);
                }
            };
            let codes: Vec<String> = r
                .codes
                .iter()
                .map(|c| format!("{}@{}", c.0, c.1.map(|n| n.to_string()).unwrap_or_default()))
                .collect();
            let hiwpd: Vec<String> = r
                .all("HIWPD")
                .map(|s| {
                    format!(
                        "v{} bin_len={:?} elems={}",
                        s.version(),
                        s.binary(1).map(|b| b.len()),
                        s.elements.len()
                    )
                })
                .collect();
            crate::depot_debug::log(&format!(
                "fints HKWPD page {page}: codes={codes:?} HIWPD segments={hiwpd:?}"
            ));
            for s in r.all("HIWPD") {
                if let Some(b) = s.binary(1) {
                    payload_len += b.len();
                    data.extend_from_slice(b);
                    data.extend_from_slice(b"\r\n");
                }
            }
            for c in &r.codes {
                // 0010/0020 only say that the message arrived and ran
                let note = format!("{} {}", c.0, c.2);
                if !c.0.starts_with('9')
                    && !matches!(c.0.as_str(), "0010" | "0020")
                    && !seen_codes.contains(&note)
                {
                    seen_codes.push(note);
                }
            }
            touchdown = r.code("3040").and_then(|c| c.3.first().cloned());
            if touchdown.is_none() {
                break;
            }
        }
        // No error code, but no holdings statement either: the bank did not answer the order
        // (#1743). That is not an empty depot, and its stored value must not look current.
        // An HIWPD with a zero-length binary (`@0@`) carries no statement either.
        if payload_len == 0 {
            return Err(CoreError::protocol(no_holdings_message(&seen_codes)));
        }
        Ok(mt535::parse(&crate::text::decode_bank_bytes(&data)))
    }

    /// Depot (KTV), then currency, price quality and max. entries (all
    /// optional, left to the bank) and the touchdown point.
    pub(super) fn hkwpd(version: u32, acc: &SepaAccount, touchdown: Option<&str>) -> Vec<u8> {
        let mut b = SegmentBuilder::new("HKWPD", 3, version).raw(&Self::ktv(acc));
        if let Some(t) = touchdown {
            b = b.raw("").raw("").raw("").de(&[t]);
        }
        b.build()
    }

    /// KTI: IBAN:BIC, or (without IBAN, e.g. loans) ::Konto:Unterkonto:280:BLZ.
    /// Consorsbank rejects the IBAN:BIC-only form ("9010 Fehler im
    /// Segmentaufbau") and wants all of IBAN:BIC:Konto:Unterkonto:280:BLZ.
    pub(super) fn kti(acc: &SepaAccount) -> String {
        if acc.blz == CONSORSBANK_BLZ && !acc.iban.is_empty() && !acc.account_number.is_empty() {
            return Self::kti_full(acc, &acc.account_number);
        }
        // Postbank, norisbank and Deutsche Bank answer HKCAZ/HKCDB with 9210 "nationale
        // Kontoverbindung erforderlich" for IBAN:BIC alone (#1702, #2040); Postbank also
        // rejects ("Keine gültige Kontoverbindung") the 10-digit number from the IBAN with its
        // 3-digit sub-account. All three get the account exactly as HIUPD lists it (as HKKAZ
        // already does through KTV).
        if acc.full_kti && !acc.iban.is_empty() && !acc.account_number.is_empty() {
            return Self::kti_full(acc, &acc.account_number);
        }
        if acc.iban.is_empty() {
            format!(
                "::{}:{}:{COUNTRY}:{}",
                escape(&acc.account_number),
                escape(&acc.sub_account),
                acc.blz
            )
        } else {
            format!("{}:{}", escape(&acc.iban), escape(&acc.bic))
        }
    }

    /// IBAN:BIC:Konto:Unterkonto:280:BLZ.
    fn kti_full(acc: &SepaAccount, number: &str) -> String {
        format!(
            "{}:{}:{}:{}:{COUNTRY}:{}",
            escape(&acc.iban),
            escape(&acc.bic),
            escape(number),
            escape(&acc.sub_account),
            acc.blz
        )
    }

    pub(super) fn ktv(acc: &SepaAccount) -> String {
        format!(
            "{}:{}:{COUNTRY}:{}",
            escape(&acc.account_number),
            escape(&acc.sub_account),
            acc.blz
        )
    }
}

/// Servers that identify an account for HKCAZ/HKCDB only with the national account (KTI
/// with Konto:Unterkonto:280:BLZ): Postbank (#1702), norisbank and Deutsche Bank, which
/// answer IBAN:BIC alone with the same 9210 "Angaben zur nationalen Kontoverbindung …
/// erforderlich" (Deutsche Bank for a maxblue Depotkonto, #2040).
fn needs_full_kti(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    [
        "hbci.postbank.de",
        "fints.norisbank.de",
        "fints.deutsche-bank.de",
    ]
    .iter()
    .any(|host| url.contains(host))
}

#[cfg(test)]
mod postbank_kti_tests {
    use super::*;

    #[test]
    fn postbank_norisbank_and_deutsche_bank_servers_need_the_national_account() {
        assert!(needs_full_kti("https://hbci.postbank.de/banking/hbci.do"));
        assert!(needs_full_kti("https://fints.norisbank.de/"));
        assert!(needs_full_kti("https://fints.deutsche-bank.de/"));
        assert!(!needs_full_kti("https://fints.dkb.de/fints"));
    }

    #[test]
    fn deutsche_bank_kti_names_the_sub_account_of_a_depotkonto() {
        // #2040: for IBAN:BIC alone the bank cannot tell the maxblue Depotkonto apart (9210)
        let acc = SepaAccount {
            iban: "DE00500700240123456700".into(),
            bic: "DEUTDEFFXXX".into(),
            account_number: "0123456".into(),
            sub_account: "01".into(),
            blz: "50070024".into(),
            full_kti: needs_full_kti("https://fints.deutsche-bank.de/"),
        };
        assert_eq!(
            FinTsConnector::kti(&acc),
            "DE00500700240123456700:DEUTDEFFXXX:0123456:01:280:50070024"
        );
    }

    #[test]
    fn postbank_kti_carries_the_upd_account_with_sub_account() {
        let acc = SepaAccount {
            iban: "DE89100100100123456789".into(),
            bic: "PBNKDEFFXXX".into(),
            account_number: "123456789".into(),
            sub_account: "000".into(),
            blz: "10010010".into(),
            full_kti: true,
        };
        assert_eq!(
            FinTsConnector::kti(&acc),
            "DE89100100100123456789:PBNKDEFFXXX:123456789:000:280:10010010"
        );
    }

    #[test]
    fn norisbank_kti_carries_the_national_account_only_with_the_flag() {
        let mut acc = SepaAccount {
            iban: "DE02100777770123456700".into(),
            bic: "NORSDE51XXX".into(),
            account_number: "1234567".into(),
            sub_account: "00".into(),
            blz: "10077777".into(),
            full_kti: needs_full_kti("https://fints.norisbank.de/"),
        };
        assert_eq!(
            FinTsConnector::kti(&acc),
            "DE02100777770123456700:NORSDE51XXX:1234567:00:280:10077777"
        );
        acc.full_kti = false;
        assert_eq!(
            FinTsConnector::kti(&acc),
            "DE02100777770123456700:NORSDE51XXX"
        );
    }
}
