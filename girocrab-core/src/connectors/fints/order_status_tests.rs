//! What the bank's answer to a payment order makes of the order (#4057): whole sessions against the
//! mock bank, from the vault's `begin_*` to what the vault stores. No answer but a confirmation may
//! end as "executed", and an unclear one is never sent again.

use super::tests::{mock_bank, order_for, reply, test_ctx};
use super::transfer::{OrderReply, classify_approval_reply, classify_submit_reply};
use super::{FinTsConnector, Phase, sepa};
use crate::connectors::tests::direct_debit_unclear::unclear;
use crate::connectors::{
    BankConnector, CancelOutcome, ChallengeKind, ChallengeResponse, TransferResult,
    TransferSession, TransferStep,
};
use crate::error::CoreError;
use crate::models::*;
use crate::test_support::TempDir;
use crate::vault::Vault;
use std::sync::Arc;

const NAME: &str = "Erika Beispiel";
const IBAN: &str = "DE89370400440532013000";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Order {
    Transfer,
    Instant,
    Batch,
    Standing,
    Debit,
}
use Order::*;
const ALL: [Order; 5] = [Transfer, Instant, Batch, Standing, Debit];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Status {
    Accepted,
    /// The approval is still open.
    Waiting,
    Refused,
    Unclear,
}
use Status::*;

/// The order's answers that ask for a TAN and for an approval in the app.
const ASK_TAN: &str = "HIRMG:2:2+0010::Nachricht entgegengenommen.'HIRMS:3:2:4+0030::Auftrag empfangen - Sicherheitsfreigabe erforderlich.'HITAN:4:6:4+4++TASK1+Bitte TAN eingeben.'";
const ASK_APP: &str = "HIRMG:2:2+3060::Bitte beachten Sie die enthaltenen Warnungen.'HIRMS:3:2:4+3955::Sicherheitsfreigabe erfolgt ueber anderen Kanal.'HITAN:4:6:4+4++TASK1+Bitte in der App freigeben.'";

const ONLY_3060: &str = "HIRMG:2:2+3060::Bitte beachten Sie die enthaltenen Warnungen.'";
const NO_CODES: &str = "";
/// Only the message arrived (#4252).
const RECEIVED: &str = "HIRMG:2:2+0010::Nachricht entgegengenommen.'";
/// The order itself, or its approval, was taken.
const TAKEN: &str =
    "HIRMG:2:2+0010::Nachricht entgegengenommen.'HIRMS:3:2:3+0010::Auftrag entgegengenommen.'";
const EXECUTED: &str =
    "HIRMG:2:2+0010::Nachricht entgegengenommen.'HIRMS:3:2:3+0020::Auftrag ausgefuehrt.'";
const REFUSED: &str =
    "HIRMG:2:2+9050::Die Nachricht enthaelt Fehler.'HIRMS:3:2:3+9210::Auftrag abgelehnt.'";
/// "Status indifferent": the bank itself does not know whether it processed the order.
const INDIFFERENT: &str =
    "HIRMG:2:2+9050::Die Nachricht enthaelt Fehler.'HIRMS:3:2:3+9000::Status indifferent.'";

/// "Doppeleinreichung": the bank already has the order (#4252).
const DUPLICATE: &str =
    "HIRMG:2:2+9050::Die Nachricht enthaelt Fehler.'HIRMS:3:2:3+9390::Doppeleinreichung.'";

/// Confirmed and refused at once.
const CONTRADICTORY: &str =
    "HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+0020::Auftrag ausgefuehrt.+9210::Auftrag abgelehnt.'";
/// The same, with "executed" said of the whole message.
const CONTRADICTORY_MESSAGE: &str =
    "HIRMG:2:2+0020::Auftrag ausgefuehrt.+9050::Fehler.'HIRMS:3:2:3+9210::Auftrag abgelehnt.'";

fn message(segments: &str) -> &'static str {
    format!("HNHBK:1:3+000000000000+300+DIALOG1+1'{segments}").leak()
}

fn begin(v: &Arc<Vault>, order: Order, account_id: i64) -> Arc<TransferSession> {
    let v = v.clone();
    let pin = "12345".to_string();
    let day = crate::dates::today() + crate::dates::days(20);
    let due = day.to_string();
    match order {
        Transfer | Instant => v.begin_transfer(
            SepaTransferRequest {
                account_id,
                recipient_name: NAME.into(),
                recipient_iban: IBAN.into(),
                recipient_bic: None,
                amount_cents: 1250,
                purpose: "Rechnung".into(),
                instant: order == Instant,
                execution_date: None,
            },
            pin,
            false,
        ),
        Batch => v.begin_batch_transfer(
            BatchTransferRequest {
                account_id,
                payments: vec![BatchPaymentInput {
                    name: NAME.into(),
                    iban: IBAN.into(),
                    bic: None,
                    amount_cents: 1250,
                    purpose: "Rechnung".into(),
                }],
                batch_booking: true,
                execution_date: None,
            },
            pin,
            false,
        ),
        Standing => v.begin_standing_order(
            StandingOrderRequest {
                account_id,
                action: StandingOrderAction::Create,
                order_row_id: None,
                recipient_name: NAME.into(),
                recipient_iban: IBAN.into(),
                recipient_bic: None,
                amount_cents: 1250,
                purpose: "Miete".into(),
                first_date: due,
                last_date: None,
                time_unit: "M".into(),
                interval: 1,
                exec_day: day.day() as u32,
            },
            pin,
            false,
        ),
        Debit => {
            let m = v.list_mandates(None).unwrap().remove(0);
            v.begin_direct_debit(
                crate::mandates::DirectDebitRequest {
                    account_id,
                    items: vec![crate::mandates::CollectionItem {
                        mandate_id: m.id,
                        amount_cents: 1250,
                        purpose: String::new(),
                        last_collection: false,
                    }],
                    collection_date: due,
                    sequence: m.next_sequence,
                    b2b_confirmed: false,
                    batch_booking: true,
                },
                pin,
                false,
            )
        }
    }
    .unwrap()
}

/// Sends `order` to a bank that gives `answers` to the order and its approval steps, approves every
/// step, and says what became of the order. Checks what must hold whatever the bank answers.
async fn status(order: Order, answers: &[&str]) -> Status {
    let dir = TempDir::new("girocrab-order-status");
    let path = dir.join("v.db").to_string_lossy().to_string();
    let v = Vault::open(path, vec![6u8; 32]).unwrap();
    v.seed_demo_data().unwrap();
    let account_id = v.list_mandates(None).unwrap()[0].account_id;
    let accounts = v.list_accounts().unwrap();
    let iban = &accounts.iter().find(|a| a.id == account_id).unwrap().iban;
    let mut replies = vec![
        message("HIRMG:2:2+0010::ok'"),
        message(&format!(
            "HIRMG:2:2+0010::ok'HISPA:3:1:3+J:{iban}:COBADEFFXXX:0532013000::280:37040044'"
        )),
    ];
    replies.extend(answers.iter().map(|a| message(a)));
    // the end of the dialog
    replies.push(message("HIRMG:2:2+0010::ok'"));
    let (url, seen) = mock_bank(replies);
    let state = serde_json::json!({
        "system_id": "123", "sec_func": "946", "tan_method_name": "", "tan_medium": "",
        "versions": {"HKSPA": [1], "HKTAN": [6], "HKCCS": [1], "HKIPZ": [1], "HKCCM": [1], "HKCDE": [1], "HKDME": [1]},
        "pain_formats": {"HKIPZ": [sepa::PAIN_DESCRIPTOR]},
        "batch_params": {"max_count": 0, "sum_required": false, "single_booking_allowed": true},
        "tan_required": {},
    });
    v.db()
        .unwrap()
        .execute(
            "UPDATE bank_connections SET connector = 'fints:50010517', login_name = 'user', state_json = ?2
             WHERE id = (SELECT connection_id FROM accounts WHERE id = ?1)",
            rusqlite::params![account_id, state.to_string()],
        )
        .unwrap();
    v.set_setting("fints.url.50010517".into(), url).unwrap();
    v.set_setting("fints.product_id".into(), "TESTPRODUCT".into())
        .unwrap();
    let stored = || -> (i64, i64) {
        let db = v.db().unwrap();
        let one = |sql: &str| db.query_row(sql, [], |r| r.get(0)).unwrap();
        (
            one(
                "SELECT (SELECT count(*) FROM transactions) + (SELECT count(*) FROM planned_transfers)
                      + (SELECT count(*) FROM standing_orders)",
            ),
            one("SELECT count(*) FROM transactions WHERE booking_text LIKE '%(Status unklar)%'"),
        )
    };
    let before = stored();

    let session = begin(&v, order, account_id);
    let mut step = session.start().await;
    for _ in 1..answers.len() {
        step = match step {
            Ok(TransferStep::NeedsChallenge { challenge })
                if challenge.kind == ChallengeKind::Code =>
            {
                session.submit_code("123456".into()).await
            }
            Ok(TransferStep::NeedsChallenge { .. } | TransferStep::StillWaiting { .. }) => {
                session.poll().await
            }
            other => panic!("{order:?} {answers:?}: ended early: {other:?}"),
        };
    }
    let after = stored();
    let case = format!("{order:?} {answers:?}: {step:?}");
    let status = match &step {
        Ok(TransferStep::Finished { .. }) => Accepted,
        Ok(TransferStep::NeedsChallenge { .. } | TransferStep::StillWaiting { .. }) => Waiting,
        Ok(TransferStep::OutcomeUnknown { reason, .. }) => {
            assert!(!reason.is_empty(), "{case}");
            Unclear
        }
        Ok(TransferStep::InstantDeclined { .. }) | Err(CoreError::Bank { .. }) => Refused,
        other => panic!("{other:?}"),
    };
    // an order is stored as such only once the bank confirmed it; an unclear one at most marked so
    let new = (after.0 - before.0, after.1 - before.1);
    match status {
        Accepted => assert!(new.0 >= 1 && new.1 == 0, "{case}: {new:?}"),
        Unclear if matches!(order, Standing | Debit) => assert_eq!(new, (0, 0), "{case}"),
        Unclear => assert_eq!(new, (1, 1), "{case}"),
        Waiting | Refused => assert_eq!(new, (0, 0), "{case}"),
    }
    let mandate = v.list_mandates(None).unwrap().remove(0).reference;
    let marked = unclear(&v, &mandate).is_some();
    assert_eq!(marked, status == Unclear && order == Debit, "{case}");
    if status == Unclear {
        // the session is over: no further step reaches the bank, no cancel claims to have worked
        assert!(matches!(
            session.poll().await,
            Err(CoreError::SessionClosed)
        ));
        assert!(matches!(
            session.cancel().await,
            CancelOutcome::CancellationUnknown { .. }
        ));
    }
    let sent = seen.lock().unwrap();
    let orders = |ids: &Vec<String>| {
        ids.iter()
            .any(|id| ["HKCCS", "HKIPZ", "HKCCM", "HKCDE", "HKDME"].contains(&id.as_str()))
    };
    assert_eq!(sent.iter().filter(|m| orders(m)).count(), 1, "{case}");
    status
}

/// `answers` (the last of them under test) must give `want` for every kind of order.
async fn check(before: &[&str], cases: &[(&str, Status)]) {
    let mut wrong = Vec::new();
    for (answer, want) in cases {
        for order in ALL {
            let got = status(order, &[before, &[*answer]].concat()).await;
            if got != *want {
                wrong.push(format!("{order:?}: {got:?}, not {want:?}: {answer}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn an_order_counts_as_accepted_only_if_the_bank_says_so() {
    check(
        &[],
        &[
            (EXECUTED, Accepted),
            (TAKEN, Accepted),
            (RECEIVED, Unclear),
            (
                "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:3+0010::Auftrag entgegengenommen.'HIRMS:4:2:4+3076::Keine starke Authentifizierung erforderlich.'",
                Accepted,
            ),
            (REFUSED, Refused),
            (ASK_TAN, Waiting),
            (ASK_APP, Waiting),
            (ONLY_3060, Unclear),
            (NO_CODES, Unclear),
            (INDIFFERENT, Unclear),
            // no approval needed, but nothing said of the order
            (
                "HIRMG:2:2+0010::ok'HIRMS:3:2:4+3076::Keine starke Authentifizierung erforderlich.'",
                Unclear,
            ),
            // a TAN is wanted, but nothing says for which order
            (
                "HIRMG:2:2+0010::ok'HIRMS:3:2:4+0030::Sicherheitsfreigabe erforderlich.'",
                Unclear,
            ),
            // success codes that say nothing about the order, or that it was withdrawn
            (
                "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:3+0900::TAN gueltig.+0025::Keine Namensabweichung.'",
                Unclear,
            ),
            (
                "HIRMG:2:2+0010::ok'HIRMS:3:2:3+0031::Auftragsstorno durchgefuehrt.'",
                Unclear,
            ),
            (CONTRADICTORY, Unclear),
            (CONTRADICTORY_MESSAGE, Unclear),
        ],
    )
    .await;
}

#[tokio::test]
async fn after_the_tan_only_a_confirmation_counts_as_accepted() {
    check(
        &[ASK_TAN],
        &[
            (EXECUTED, Accepted),
            (TAKEN, Accepted),
            (RECEIVED, Unclear),
            (
                "HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+9941::TAN ungueltig.'",
                Refused,
            ),
            (ONLY_3060, Unclear),
            (NO_CODES, Unclear),
            (INDIFFERENT, Unclear),
            (DUPLICATE, Unclear),
            // asked for again instead of confirmed
            (ASK_TAN, Unclear),
            (ASK_APP, Unclear),
            (
                "HIRMG:2:2+0010::ok'HIRMS:3:2:3+0020::ok.+3918::Kompetenz nicht ausreichend, weitere TAN erforderlich.'",
                Unclear,
            ),
            (
                "HIRMG:2:2+9800::Dialog abgebrochen.'HIRMS:3:2:3+0020::Auftrag ausgefuehrt.'",
                Unclear,
            ),
            (CONTRADICTORY, Unclear),
            (CONTRADICTORY_MESSAGE, Unclear),
        ],
    )
    .await;
}

#[tokio::test]
async fn an_app_approval_stays_open_until_the_bank_answers_for_the_order() {
    let pending = "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:3+3956::Starke Kundenauthentifizierung noch ausstehend.'";
    check(
        &[ASK_APP, pending],
        &[
            (EXECUTED, Accepted),
            (TAKEN, Accepted),
            (RECEIVED, Unclear),
            // declined in the app
            (
                "HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+9955::Auftrag abgelehnt.'",
                Refused,
            ),
            (pending, Waiting),
            (ONLY_3060, Waiting),
            (NO_CODES, Waiting),
            (INDIFFERENT, Unclear),
            (DUPLICATE, Unclear),
            (CONTRADICTORY, Unclear),
            (CONTRADICTORY_MESSAGE, Unclear),
            // no HITAN
            (
                "HIRMG:2:2+0010::ok'HIRMS:3:2:3+3955::Sicherheitsfreigabe erfolgt ueber anderen Kanal.'",
                Unclear,
            ),
        ],
    )
    .await;
}

/// 9210 after the approval may mean that the bank no longer finds the order because it has
/// carried it out (#1121, there with 3045 before it): unclear. Before the approval it is a refusal.
#[tokio::test]
async fn a_refusal_after_the_approval_leaves_the_order_unclear() {
    // the approval is given, but the bank does not say 3045
    let passed_on =
        "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:3+3982::Status kann einige Minuten dauern.'";
    let not_found = "HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+9210::Keine Daten zur Auftragsreferenz.'";
    for before in [&[ASK_TAN][..], &[ASK_APP], &[ASK_APP, passed_on]] {
        for answer in [REFUSED, not_found] {
            for order in ALL {
                let got = status(order, &[before, &[answer]].concat()).await;
                assert_eq!(got, Unclear, "{order:?} {before:?} {answer}");
            }
        }
    }
    // before the approval it is a refusal
    for order in ALL {
        assert_eq!(status(order, &[REFUSED]).await, Refused, "{order:?}");
    }
}

/// The bank already has the order: no order may be offered or sent again.
#[tokio::test]
async fn a_duplicate_is_unclear_and_never_a_plain_refusal() {
    for order in ALL {
        assert_eq!(status(order, &[DUPLICATE]).await, Unclear, "{order:?}");
    }
    // next to a refused TAN as well
    for instant in [false, true] {
        let answer =
            "HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+9390::Doppeleinreichung.+9941::TAN ungueltig.'";
        let bank = reply(answer.as_bytes());
        for got in [
            classify_submit_reply(&bank, instant, 3),
            classify_approval_reply(&bank, instant),
        ] {
            assert!(matches!(got, OrderReply::Unknown(_)), "{got:?}");
        }
    }
}

/// The bank asks for the approval and reports an error in the same answer: it may have the order.
#[tokio::test]
async fn an_error_next_to_an_open_approval_is_unclear() {
    for order in ALL {
        for code in ["3955", "3956"] {
            let answer = format!(
                "HIRMG:2:2+9050::Teilweise fehlerhaft.'HIRMS:3:2:3+{code}::Bitte in der App freigeben.'"
            );
            assert_eq!(status(order, &[&answer]).await, Unclear, "{order:?} {code}");
        }
    }
}

/// Postbank after the approval of an instant transfer (#1121): no 0xxx, but the bank has taken the
/// order and only its status is to be asked for. Any other order gets no such answer.
#[tokio::test]
async fn a_handed_over_instant_transfer_is_accepted() {
    let handed_over = "HIRMG:2:2+3060::Bitte beachten Sie die enthaltenen Warnungen.'HIRMS:3:2:3+3045::SEPA-Instant Payment Statusabfrage HKIPS veranlassen.+3982::Status kann einige Minuten dauern.'";
    for before in [&[ASK_APP][..], &[ASK_TAN], &[]] {
        let answers = [before, &[handed_over]].concat();
        assert_eq!(status(Instant, &answers).await, Accepted, "{before:?}");
        assert_eq!(status(Transfer, &answers).await, Unclear, "{before:?}");
    }
}

/// A connector whose order goes to `url`; the bank wants the name check for HKCCS if `listed`.
fn name_checking(url: String, listed: bool) -> FinTsConnector {
    let mut c = FinTsConnector::new("50010517");
    c.url = url;
    c.product_id = "TESTPRODUCT".into();
    c.st.sec_func = "946".into();
    c.st.vop_format = "urn:iso:std:iso:20022:tech:xsd:pain.002.001.14".into();
    if listed {
        c.st.vop_orders = vec!["HKCCS".into()];
    }
    order_for(&mut c);
    c
}

fn is_unclear(c: &FinTsConnector) -> bool {
    matches!(c.result, TransferResult::Unknown { .. })
}

/// The login may have been approved in the same dialog: its reference must not be asked for the
/// order, or the bank confirms the login and GiroCrab reads it as the order's confirmation.
#[tokio::test]
async fn an_order_without_its_own_reference_never_uses_the_one_of_the_login() {
    let ask = "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:4+3955::Bitte in der App freigeben.'";
    let (url, seen) = mock_bank(vec![message(ask), message(EXECUTED)]);
    let mut c = name_checking(url, false);
    c.task_reference = Some("LOGIN".into());
    // no approval step that cannot go on: unclear at once
    let phase = c.submit_order(&test_ctx(), "HKCCS").await;
    assert!(matches!(phase, Ok(Phase::Ready)), "{phase:?}");
    assert!(is_unclear(&c) && c.order_submitted());
    assert_eq!(seen.lock().unwrap().len(), 1, "nothing asked for LOGIN");
}

/// The bank asks for the name check (9076), which normally sends the order again with it. Not when
/// the same answer also says that it took the order, that it does not know, or that its approval is
/// under way.
#[tokio::test]
async fn an_order_the_bank_may_have_taken_is_not_sent_again_for_the_name_check() {
    let refused = "9076::Namensabgleich erforderlich.";
    for (answer, sent) in [
        (refused.to_string(), 2),
        (format!("0020::Auftrag ausgefuehrt.+{refused}"), 1),
        (format!("9000::Status indifferent.+{refused}"), 1),
        (format!("3955::Bitte in der App freigeben.+{refused}"), 1),
    ] {
        let first = message(&format!("HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+{answer}'"));
        // with the name check in front the order is segment 4
        let second = "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:4+0020::Auftrag ausgefuehrt.'";
        let (url, seen) = mock_bank(vec![first, message(second)]);
        let mut c = name_checking(url, false);
        let phase = c.submit_order(&test_ctx(), "HKCCS").await;
        assert_eq!(seen.lock().unwrap().len(), sent, "{answer}: {phase:?}");
        if sent == 2 {
            assert!(matches!(phase, Ok(Phase::Ready)) && !is_unclear(&c));
        }
    }
}

/// Executed although the name could not be checked, or while the check still runs: asking the user to
/// confirm the name would send the order a second time.
#[tokio::test]
async fn an_order_executed_with_the_name_check_needs_no_confirmation() {
    let failed = "HIVPP:5:1:3+@4@ABCD+++++DE89370400440532013000::::RVNA'";
    let running = "HIVPP:5:1:3+@4@ABCD++@4@POLL+++DE89370400440532013000::::PDNG++1'";
    for check in [failed, running] {
        let answer = format!(
            "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:3+3091::VOP-Ausfuehrungsauftrag nicht benoetigt.'HIRMS:4:2:4+0020::Auftrag ausgefuehrt.'{check}"
        );
        let polled = format!("HIRMG:2:2+3060::Hinweise.'{failed}");
        let (url, seen) = mock_bank(vec![message(&answer), message(&polled)]);
        let mut c = name_checking(url, true);
        let phase = c.submit_order(&test_ctx(), "HKCCS").await;
        assert!(matches!(phase, Ok(Phase::Ready)), "{check}: {phase:?}");
        assert!(!is_unclear(&c), "{check}");
        assert_eq!(seen.lock().unwrap().len(), 1, "{check}");
    }
}

/// The approval of the order is already open and the name does not match: the user sees the name
/// first, then the challenge the bank already sent, and the order never goes out again. It does only
/// if the bank wants the confirmation (3945) and has not executed the order. Without a challenge to go
/// on with, its state is unclear.
#[tokio::test]
async fn confirming_the_name_never_sends_an_order_again_that_waits_for_its_approval() {
    let app = "3955::Bitte in der App freigeben.";
    let tan = "0030::Sicherheitsfreigabe erforderlich.";
    let hitan = "HITAN:7:7:5+4++ORDER+Bitte freigeben.'";
    let (unneeded, wanted) = ("3091::Nicht benoetigt.", "3945::Bestaetigung noetig.");
    let (received, executed) = ("0010::Auftrag erhalten.", "0020::Auftrag ausgefuehrt.");
    // name check, order, approval, challenge => asked for the name, messages, unclear
    for (check, order, approval, challenge, asks, sent, unclear) in [
        (unneeded, received, app, hitan, true, 1, false),
        ("3060::Hinweis.", received, app, hitan, true, 1, false),
        (
            "3090::Ergebnis pruefen.",
            received,
            tan,
            hitan,
            true,
            1,
            false,
        ),
        ("3060::Hinweis.", executed, app, hitan, true, 1, false),
        ("3060::Hinweis.", received, tan, "", false, 1, true),
        (wanted, executed, app, hitan, false, 1, true),
        // control: the bank wants the confirmation, which goes out with the order
        (wanted, "3060::Hinweis.", app, hitan, true, 2, false),
    ] {
        let answer = format!(
            "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:3+{check}'HIRMS:4:2:4+{order}'HIRMS:5:2:5+{approval}'HIVPP:6:1:3+@4@ABCD+++++DE89370400440532013000::::RVNM'{challenge}"
        );
        let case = format!("{check} {order} {approval} {challenge}");
        let again = format!("HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:5+{app}'{hitan}");
        let (url, seen) = mock_bank(vec![message(&answer), message(&again)]);
        let mut c = name_checking(url, true);
        let phase = c.submit_order(&test_ctx(), "HKCCS").await;
        assert_eq!(
            matches!(phase, Ok(Phase::ConfirmPayee(_))),
            asks,
            "{case}: {phase:?}"
        );
        // while the user looks at the name, only the bank's app can complete the order
        let in_app = asks && sent == 1 && approval == app;
        assert_eq!(c.approval_open_in_app(), in_app, "{case}");
        if asks {
            let phase = c.confirm_payee(&test_ctx()).await;
            let open = matches!(phase, Ok(Phase::Challenge(_) | Phase::Pending(_)));
            assert!(open, "{case}: {phase:?}");
        }
        assert_eq!(seen.lock().unwrap().len(), sent, "{case}");
        // an order that still waits for its approval has no result yet
        let ended = matches!(phase, Ok(Phase::Ready));
        assert_eq!(ended && is_unclear(&c), unclear, "{case}");
        if asks && sent == 1 {
            // the approval goes on alone, with HKVPA unless the bank needs none
            let _ = c.respond(&test_ctx(), ChallengeResponse::Poll).await;
            let approval = seen.lock().unwrap()[1].join(" ");
            assert!(!approval.contains("HKCCS"), "{case}: {approval}");
            let with_check = approval.contains("HKVPA");
            assert_eq!(with_check, check != unneeded, "{case}: {approval}");
        }
    }
}

/// What becomes of an order after its name check.
#[derive(Clone, Copy, Debug, PartialEq)]
enum After {
    /// sent again with HKVPA: the bank does not have it
    SentAgain,
    /// goes on with the challenge the bank already issued
    Approval,
    Executed,
    Unclear,
}

/// Every way to send an order again after its name check, against everything the bank may have said of
/// it before: it goes out a second time only if the bank can neither have taken it nor hold it for
/// approval. What the first answer said counts although the bank is asked for the result again.
#[tokio::test]
async fn after_the_name_check_an_order_the_bank_may_have_is_never_sent_again() {
    use After::*;
    const HITAN: &str = "HITAN:8:7:5+4++ORDER+Bitte freigeben.'";
    // HKVPP is segment 3, the order 4, HKTAN 5. Said of the order => (name does not match at once,
    // result only after asking again) for a regular transfer, then what differs for an instant one
    let cases: &[(&str, &str, After, After, Option<After>)] = &[
        ("", "", SentAgain, SentAgain, None),
        ("HIRMS:4:2:3+3945::Noetig.'", "", SentAgain, SentAgain, None),
        // received: not binding while the name is still checked, the confirmation goes out with the
        // order (FinTS VOP 1.02, E.8.1 no. 4)
        ("HIRMS:4:2:4+0010::Erhalten.'", "", Unclear, SentAgain, None),
        (
            "HIRMS:4:2:4+0020::Ausgefuehrt.'",
            "",
            Executed,
            Executed,
            None,
        ),
        (
            "HIRMS:4:2:4+0021::Ausgefuehrt.'",
            "",
            Executed,
            Executed,
            None,
        ),
        (
            "HIRMS:4:2:5+0020::Ausgefuehrt.'",
            "",
            Executed,
            Executed,
            None,
        ),
        (
            "HIRMS:4:2:4+3045::Weitergeleitet.'",
            "",
            SentAgain,
            SentAgain,
            Some(Executed),
        ),
        (
            "HIRMS:4:2:5+3045::Weitergeleitet.'",
            "",
            SentAgain,
            SentAgain,
            Some(Executed),
        ),
        // of the whole message: may mean the name check
        ("HIRMG:4:2+0020::Ausgefuehrt.'", "", Unclear, Unclear, None),
        // executed, whatever else it wants
        (
            "HIRMS:4:2:4+0020::Ausgefuehrt.+3945::Noetig.'",
            "",
            Unclear,
            Unclear,
            None,
        ),
        (
            "HIRMS:4:2:5+0020::Ausgefuehrt.+3955::App.'",
            HITAN,
            Approval,
            Approval,
            None,
        ),
        // held for approval
        ("HIRMS:4:2:5+3955::App.'", HITAN, Approval, Approval, None),
        ("HIRMS:4:2:5+3956::App.'", HITAN, Approval, Approval, None),
        ("HIRMS:4:2:5+0030::TAN.'", HITAN, Approval, Approval, None),
        ("HIRMS:4:2:5+0030::TAN.'", "", Unclear, Unclear, None),
        ("HIRMS:4:2:5+3955::App.'", "", Unclear, Unclear, None),
        (
            "HIRMS:4:2:3+3091::Unnoetig.'HIRMS:5:2:5+3955::App.'",
            HITAN,
            Approval,
            Approval,
            None,
        ),
        // the bank wants the confirmation first, together with the order
        (
            "HIRMS:4:2:3+3945::Noetig.'HIRMS:5:2:5+3955::App.'",
            HITAN,
            SentAgain,
            SentAgain,
            None,
        ),
        // taken, or no telling
        ("HIRMS:4:2:3+3091::Unnoetig.'", "", Unclear, Unclear, None),
        ("HIRMS:4:2:4+0031::Storniert.'", "", Unclear, Unclear, None),
        (
            "HIRMS:4:2:4+3042::Keine Antwort.'",
            "",
            Unclear,
            Unclear,
            None,
        ),
        (
            "HIRMS:4:2:5+3918::Weitere TAN.'",
            "",
            Unclear,
            Unclear,
            None,
        ),
        ("HIRMS:4:2:5+3957::Offen.'", "", Unclear, Unclear, None),
    ];
    let mut runs = tokio::task::JoinSet::new();
    for &(said, challenge, at_once, later, instant_differs) in cases {
        for instant in [false, true] {
            for asked_again in [None, Some("RVNM"), Some("RCVC")] {
                let expected = if asked_again.is_some() {
                    later
                } else {
                    at_once
                };
                let expected = instant_differs.filter(|_| instant).unwrap_or(expected);
                runs.spawn(async move {
                    let got = name_checked(said, challenge, instant, asked_again, "").await;
                    let case = format!("{said}{challenge} instant={instant} {asked_again:?}");
                    (got != expected).then(|| format!("{case}: {got:?}, not {expected:?}"))
                });
            }
        }
    }
    let wrong: Vec<_> = runs.join_all().await.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 3945 with the result voids an approval that was open before, so the order goes out again with the
/// confirmation (FinTS VOP 1.02, E.8.1 no. 5). It does not undo that the bank may have executed it.
#[tokio::test]
async fn a_result_that_voids_the_open_approval_sends_the_order_again() {
    use After::*;
    const HITAN: &str = "HITAN:8:7:5+4++ORDER+Bitte freigeben.'";
    let void = "HIRMS:3:2:3+3945::Freigabe kann nicht erteilt werden.'";
    // side by side: each one waits a second before it asks for the result
    let mut runs = tokio::task::JoinSet::new();
    for (said, challenge, expected) in [
        ("HIRMS:4:2:4+0010::Erhalten.'", "", SentAgain),
        ("HIRMS:4:2:5+3955::App.'", HITAN, SentAgain),
        ("HIRMS:4:2:5+0030::TAN.'", HITAN, SentAgain),
        ("HIRMS:4:2:5+0030::TAN.'", "", SentAgain),
        ("HIRMG:4:2+0020::Ausgefuehrt.'", "", Unclear),
        ("HIRMS:4:2:4+3042::Keine Antwort.'", "", Unclear),
        ("HIRMS:4:2:3+3091::Unnoetig.'", "", Unclear),
    ] {
        for result in ["RVNM", "RCVC"] {
            runs.spawn(async move {
                let got = name_checked(said, challenge, false, Some(result), void).await;
                assert_eq!(got, expected, "{said}{challenge} {result}");
            });
        }
    }
    runs.join_all().await;
}

/// Sends an order whose name check says `said` + `challenge` of it, with RVNM at once or, asked for
/// again, `asked_again` and `later`; the user confirms the name and approves the order.
async fn name_checked(
    said: &str,
    challenge: &str,
    instant: bool,
    asked_again: Option<&str>,
    later: &str,
) -> After {
    let result = |id: &str, code: &str| {
        format!("HIVPP:7:1:3+@4@ABCD++{id}+++DE89370400440532013000::::{code}++1'")
    };
    let first = match asked_again {
        Some(_) => result("@4@POLL", "PDNG"),
        None => result("", "RVNM"),
    };
    let warning = "HIRMG:2:2+3060::Hinweise.'";
    let mut answers = vec![message(&format!("{warning}{said}{first}{challenge}"))];
    if let Some(code) = asked_again {
        answers.push(message(&format!("{warning}{later}{}", result("", code))));
    }
    // to the order sent again, or to its approval
    answers.push(message(&format!(
        "{warning}HIRMS:3:2:5+3955::App.'HITAN:4:7:5+4++AGAIN+Bitte freigeben.'"
    )));
    let (url, seen) = mock_bank(answers);
    let mut c = name_checking(url, true);
    c.order.as_mut().unwrap().instant = instant;
    let mut phase = c.submit_order(&test_ctx(), "HKCCS").await.unwrap();
    if matches!(phase, Phase::ConfirmPayee(_)) {
        phase = c.confirm_payee(&test_ctx()).await.unwrap();
    } else if asked_again != Some("RCVC") {
        // a challenge would skip the warning about the name
        assert!(matches!(phase, Phase::Ready), "{said}: {phase:?}");
    }
    let orders = seen
        .lock()
        .unwrap()
        .iter()
        .flatten()
        .filter(|id| *id == "HKCCS")
        .count();
    match (&phase, &c.result) {
        _ if orders > 1 => After::SentAgain,
        (Phase::Ready, TransferResult::Unknown { .. }) => After::Unclear,
        (Phase::Ready, _) => After::Executed,
        _ => {
            assert_eq!(c.task_reference.as_deref(), Some("ORDER"), "{said}");
            After::Approval
        }
    }
}

/// The bank holds the order for its approval and then refuses to say more about the name: that does
/// not make the order a refused one, which the user would send again.
#[tokio::test]
async fn a_refused_name_check_does_not_refuse_an_order_the_bank_holds() {
    let pending = "HIVPP:7:1:3+@4@ABCD++@4@POLL+++DE89370400440532013000::::PDNG++1'";
    let refused = "HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+9210::Unbekannte Polling-ID.'";
    for (said, held) in [
        (
            "HIRMS:4:2:5+3955::App.'HITAN:8:7:5+4++ORDER+Bitte freigeben.'",
            true,
        ),
        ("", false),
    ] {
        let first = format!("HIRMG:2:2+3060::Hinweise.'{said}{pending}");
        let (url, _) = mock_bank(vec![message(&first), message(refused)]);
        let mut c = name_checking(url, true);
        let phase = c.submit_order(&test_ctx(), "HKCCS").await;
        assert_eq!(
            matches!(phase, Ok(Phase::Ready)) && is_unclear(&c),
            held,
            "{phase:?}"
        );
        assert_eq!(phase.is_err(), !held, "{phase:?}");
    }
}

/// An instant payment handed over (3045) and refused at once: never offered as a regular transfer.
#[test]
fn an_instant_transfer_handed_over_and_refused_at_once_is_unclear() {
    for seg in ["HIRMS:3:2:3", "HIRMS:3:2:4", "HIRMG:3:2"] {
        let answer = format!("{seg}+3045::Weitergeleitet.'HIRMS:4:2:3+9210::Abgelehnt.'");
        let mut bank = reply(answer.as_bytes());
        bank.sent = [(3, "HKIPZ".to_string()), (4, "HKTAN".to_string())].into();
        for got in [
            classify_submit_reply(&bank, true, 3),
            classify_approval_reply(&bank, true),
        ] {
            assert!(matches!(got, OrderReply::Unknown(_)), "{seg}: {got:?}");
        }
        // control: 3045 speaks only of instant payments
        let got = classify_submit_reply(&bank, false, 3);
        assert_eq!(got, OrderReply::Rejected, "{seg}");
    }
}

/// "Executed" on the approval that went along with the order, next to a refusal: contradictory.
#[test]
fn an_order_executed_on_its_approval_and_refused_at_once_is_unclear() {
    for refusal in ["9210::Auftrag abgelehnt.", "9941::TAN ungueltig."] {
        let classify = |code: &str| {
            let answer = format!("HIRMG:2:2+9050::Fehler.'HIRMS:3:2:4+{code}+{refusal}'");
            let mut bank = reply(answer.as_bytes());
            bank.sent = [(3, "HKCCS".to_string()), (4, "HKTAN".to_string())].into();
            classify_submit_reply(&bank, false, 3)
        };
        let got = classify("0020::Auftrag ausgefuehrt.");
        assert!(matches!(got, OrderReply::Unknown(_)), "{refusal} {got:?}");
        // control: what the bank says of the approval alone does not blur the refusal
        let got = classify("0010::Entgegengenommen.");
        assert_eq!(got, OrderReply::Rejected, "{refusal}");
    }
}

/// "Executed" counts only where the bank says it of the order: on the signature or on a segment
/// GiroCrab never sent it confirms nothing, and on the signature it does not blur a clear refusal.
#[test]
fn executed_counts_only_for_a_segment_that_carries_the_order() {
    let sent = [(2, "HNSHK"), (3, "HKVPA"), (4, "HKTAN"), (5, "HNSHA")];
    for (seg, confirms, refused) in [
        (2, false, true),
        (3, true, false),
        (4, true, false),
        (5, false, true),
        // no telling what it means: neither a confirmation nor a clear refusal
        (9, false, false),
    ] {
        // 3045 (handed over) speaks only of instant payments
        for (code, instant, counts) in [
            ("0020", false, true),
            ("3045", true, true),
            ("3045", false, false),
        ] {
            let executed = format!("HIRMS:3:2:{seg}+{code}::Auftrag ausgefuehrt.'");
            let classify = |rest: &str| {
                let answer = format!("HIRMG:2:2+3060::Hinweise.'{executed}{rest}");
                let mut bank = reply(answer.as_bytes());
                bank.sent = sent.map(|(n, id)| (n, id.to_string())).into();
                classify_approval_reply(&bank, instant)
            };
            let case = format!("{code}@{seg} instant={instant}");
            let accepted = classify("") == OrderReply::Accepted;
            assert_eq!(accepted, confirms && counts, "{case}");
            let got = classify("HIRMS:4:2:4+9941::TAN ungueltig.'");
            assert_eq!(
                got == OrderReply::Rejected,
                refused || !counts,
                "{case}: {got:?}"
            );
        }
    }
}

/// The approval went out with HKVPA, which has the order executed: "executed" there and a refusal
/// next to it is as contradictory as on the approval itself, so nothing may be offered again.
#[test]
fn an_approval_executed_and_refused_at_once_is_unclear() {
    for refusal in ["9210::Auftrag abgelehnt.", "9941::TAN ungueltig."] {
        let answer = format!(
            "HIRMG:2:2+9050::Fehler.'HIRMS:3:2:3+0020::Auftrag ausgefuehrt.'HIRMS:4:2:4+{refusal}'"
        );
        let mut bank = reply(answer.as_bytes());
        bank.sent = [(3, "HKVPA".to_string()), (4, "HKTAN".to_string())].into();
        for instant in [true, false] {
            let got = classify_approval_reply(&bank, instant);
            let OrderReply::Unknown(why) = got else {
                panic!("{refusal} {got:?}")
            };
            // never "refused" next to "executed"
            let warns = why.contains("schon ausgeführt") && !why.contains("wurde abgelehnt");
            assert_eq!(warns, refusal.starts_with("9210"), "{why}");
        }
        // control: the refusal alone; 9210 may also mean that the bank no longer finds the order
        bank.codes.retain(|c| c.0 != "0020");
        let refused = classify_approval_reply(&bank, false) == OrderReply::Rejected;
        assert_eq!(refused, refusal.starts_with("9941"), "{refusal}");
    }
}

/// What the bank says about the name check, or about a message with one, does not confirm the order.
#[test]
fn the_answer_to_the_name_check_does_not_confirm_the_order() {
    let executed = "HIRMG:2:2+3060::Hinweise.'HIRMS:3:2:3+0020::Auftrag ausgefuehrt.'";
    let executed_message = "HIRMG:2:2+0020::Auftrag ausgefuehrt.'";
    for (answer, sent, confirmed) in [
        (executed, &["HKCCS", "HKTAN"][..], true),
        (executed, &["HKVPP"], false),
        (executed, &["HKVPP", "HKCCS", "HKTAN"], false),
        (executed, &["HKVPA", "HKCCS", "HKTAN"], false),
        // with the approval HKVPA is what has the order executed
        (executed, &["HKVPA", "HKTAN"], true),
        (executed_message, &["HKCCS", "HKTAN"], true),
        (executed_message, &["HKTAN"], true),
        (executed_message, &["HKVPP"], false),
        (executed_message, &["HKVPP", "HKCCS", "HKTAN"], false),
        // the message arrived, whatever it carried
        (RECEIVED, &["HKCCS", "HKTAN"], false),
        (RECEIVED, &["HKTAN"], false),
        (RECEIVED, &["HKVPP"], false),
        (RECEIVED, &["HKVPP", "HKCCS", "HKTAN"], false),
    ] {
        let mut bank = reply(answer.as_bytes());
        bank.sent = (3..).zip(sent.iter().map(|id| id.to_string())).collect();
        let mut c = name_checking(String::new(), false);
        assert!(matches!(c.finish_submit(&bank), Ok(Phase::Ready)));
        assert_eq!(
            is_unclear(&c),
            !confirmed,
            "{sent:?} {answer}: {:?}",
            c.result
        );
    }
}
