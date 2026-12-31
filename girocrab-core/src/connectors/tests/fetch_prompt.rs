//! `SyncSession` with a connector that asks during `fetch` (#1730, ADR 0002):
//! the question reaches the front end as a normal challenge step, the answer
//! goes back into the running fetch.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use super::*;
use crate::secret::{SecretJson, SecretString};
use crate::vault::Vault;

/// What the scripted connector saw.
#[derive(Default)]
struct Seen {
    answers: Vec<String>,
    had_prompt: Option<bool>,
    finished: bool,
}

/// Logs in without a challenge, then asks `questions` times during the fetch
/// and delivers one account.
struct Asking {
    questions: usize,
    seen: Arc<Mutex<Seen>>,
}

fn code_challenge() -> Challenge {
    Challenge {
        kind: ChallengeKind::Code,
        title: "TAN".into(),
        message: "Bitte TAN eingeben".into(),
        method_name: String::new(),
        redirect_url: None,
        image: None,
        expires_in_seconds: None,
        poll_interval_seconds: 0,
    }
}

#[async_trait]
impl BankConnector for Asking {
    async fn begin(&mut self, _ctx: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Err(CoreError::protocol("no login challenge"))
    }
    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        self.seen.lock().unwrap().had_prompt = Some(ctx.prompt.is_some());
        if let Some(prompt) = &ctx.prompt {
            for _ in 0..self.questions {
                let answer = match prompt.ask(Phase::Challenge(code_challenge())).await? {
                    PromptAnswer::Code(c) => format!("code {}", c.expose()),
                    PromptAnswer::Poll => "poll".into(),
                    PromptAnswer::Skip => "skip".into(),
                };
                self.seen.lock().unwrap().answers.push(answer);
            }
        }
        Ok(FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "DE89370400440532013000".into(),
                name: "Tagesgeld".into(),
                owner: String::new(),
                iban: "DE89370400440532013000".into(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Savings,
                balance_cents: 100,
                balance_date: "2026-11-23".into(),
            }],
            ..Default::default()
        })
    }
    async fn finish(&mut self, _ctx: &ConnectContext) {
        self.seen.lock().unwrap().finished = true;
    }
}

/// A fresh vault with one FinTS login; returns the vault and the login's id.
fn test_vault() -> (Arc<Vault>, i64) {
    let dir = crate::test_support::thread_temp_path("gc-fetch-prompt");
    std::fs::create_dir_all(&dir).unwrap();
    let vault = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    let connection_id = vault
        .add_bank_connection(ConnectorKind::FinTsGeneric, String::new(), "login".into())
        .unwrap();
    (vault, connection_id)
}

fn session(questions: usize) -> (SyncSession, Arc<Vault>, Arc<Mutex<Seen>>) {
    let (vault, connection_id) = test_vault();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let ctx = ConnectContext {
        connection_id,
        since: "2026-01-01".into(),
        ..Default::default()
    };
    let connector = Asking {
        questions,
        seen: seen.clone(),
    };
    let s = SyncSession::new(
        vault.clone(),
        ConnectorKind::FinTsGeneric,
        Box::new(connector),
        ctx,
        None,
    );
    (s, vault, seen)
}

fn stored_accounts(vault: &Vault) -> usize {
    vault.list_accounts().unwrap().len()
}

#[tokio::test]
async fn questions_during_the_fetch_come_as_challenges_and_the_answers_go_back() {
    let (s, vault, seen) = session(2);
    assert!(!s.is_fetching());
    let step = s.start().await.unwrap();
    assert!(matches!(step, SyncStep::NeedsChallenge { .. }));
    // the question is one of the fetch: the front end may offer to skip it
    assert!(s.is_fetching());
    // nothing is stored while the fetch waits
    assert_eq!(stored_accounts(&vault), 0);
    let step = s.submit_code("123456".into()).await.unwrap();
    assert!(matches!(step, SyncStep::NeedsChallenge { .. }));
    let step = s.skip().await.unwrap();
    assert!(matches!(step, SyncStep::Finished { .. }), "{step:?}");
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.answers, ["code 123456", "skip"]);
        assert!(seen.finished);
    }
    assert_eq!(stored_accounts(&vault), 1);
    assert!(matches!(s.poll().await, Err(CoreError::SessionClosed)));
}

#[tokio::test]
async fn cancelling_during_the_fetch_stores_nothing_and_closes_the_dialog() {
    let (s, vault, seen) = session(1);
    assert!(matches!(
        s.start().await.unwrap(),
        SyncStep::NeedsChallenge { .. }
    ));
    s.cancel().await;
    {
        let seen = seen.lock().unwrap();
        assert!(seen.answers.is_empty());
        assert!(seen.finished);
    }
    assert_eq!(stored_accounts(&vault), 0);
    assert!(s.stored().is_none());
    assert!(matches!(
        s.submit_code("1".into()).await,
        Err(CoreError::SessionClosed)
    ));
}

/// #4114: the user cancels while the finished fetch is being stored, before the front end has
/// seen the result.
#[tokio::test]
async fn a_cancel_after_the_fetch_was_stored_tells_so() {
    let (s, vault, _) = session(0);
    assert!(s.stored().is_none());
    drop(s.start().await.unwrap());
    s.cancel().await;
    assert_eq!(stored_accounts(&vault), 1);
    assert_eq!(s.stored().unwrap().accounts_updated, 1);
}

#[tokio::test]
async fn an_automatic_sync_gets_no_prompt() {
    let (s, vault, seen) = session(1);
    s.set_quiet();
    assert!(matches!(
        s.start().await.unwrap(),
        SyncStep::Finished { .. }
    ));
    assert_eq!(seen.lock().unwrap().had_prompt, Some(false));
    assert_eq!(stored_accounts(&vault), 1);
}

#[tokio::test]
async fn begin_quiet_sync_starts_a_session_that_asks_nobody() {
    // with `an_automatic_sync_gets_no_prompt`: no prompt reaches the fetch
    let (vault, connection_id) = test_vault();
    let s = vault
        .clone()
        .begin_quiet_sync(connection_id, String::new(), true)
        .unwrap();
    assert!(!s.is_interactive());
}

#[tokio::test]
async fn begin_sync_starts_a_session_that_may_ask() {
    let (vault, connection_id) = test_vault();
    let s = vault
        .clone()
        .begin_sync(connection_id, String::new(), true)
        .unwrap();
    assert!(s.is_interactive());
}

#[tokio::test]
async fn a_login_challenge_cannot_be_skipped() {
    let (s, _vault, seen) = session(0);
    assert!(matches!(
        s.skip().await,
        Err(CoreError::InvalidInput { .. })
    ));
    // the session is still there for the login
    assert!(matches!(
        s.start().await.unwrap(),
        SyncStep::Finished { .. }
    ));
    assert_eq!(seen.lock().unwrap().had_prompt, Some(true));
}

/// Asks once; after the answer it waits for `bank` (the TAN on its way), then
/// notes whether the sync was cancelled meanwhile before its next request.
struct SlowBank {
    bank: Arc<tokio::sync::Notify>,
    tan_sent: Option<tokio::sync::oneshot::Sender<()>>,
    saw_cancel: Arc<Mutex<Option<bool>>>,
}

#[async_trait]
impl BankConnector for SlowBank {
    async fn begin(&mut self, _ctx: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Err(CoreError::protocol("no login challenge"))
    }
    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let prompt = ctx.prompt.as_ref().unwrap();
        prompt.ask(Phase::Challenge(code_challenge())).await?;
        let _ = self.tan_sent.take().unwrap().send(());
        self.bank.notified().await;
        *self.saw_cancel.lock().unwrap() = Some(ctx.cancelled.is_set());
        Ok(FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: "DE89370400440532013000".into(),
                name: "Tagesgeld".into(),
                owner: String::new(),
                iban: "DE89370400440532013000".into(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::Savings,
                balance_cents: 100,
                balance_date: "2026-11-23".into(),
            }],
            ..Default::default()
        })
    }
}

#[tokio::test]
async fn a_cancel_while_the_tan_is_on_its_way_stores_nothing() {
    // review of #1733: `submit_code` holds the session while the bank answers;
    // a cancel then must still stop further requests and the storing
    let (vault, connection_id) = test_vault();
    let bank = Arc::new(tokio::sync::Notify::new());
    let (tan_sent, sent) = tokio::sync::oneshot::channel();
    let saw_cancel = Arc::new(Mutex::new(None));
    let connector = SlowBank {
        bank: bank.clone(),
        tan_sent: Some(tan_sent),
        saw_cancel: saw_cancel.clone(),
    };
    let ctx = ConnectContext {
        connection_id,
        since: "2026-01-01".into(),
        ..Default::default()
    };
    let s = Arc::new(SyncSession::new(
        vault.clone(),
        ConnectorKind::FinTsGeneric,
        Box::new(connector),
        ctx,
        None,
    ));
    assert!(matches!(
        s.start().await.unwrap(),
        SyncStep::NeedsChallenge { .. }
    ));
    // bounded: a cancel that waits for the running step again would hang here
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let submit = tokio::spawn({
            let s = s.clone();
            async move { s.submit_code("123456".into()).await }
        });
        sent.await.unwrap();
        let cancel = tokio::spawn({
            let s = s.clone();
            async move { s.cancel().await }
        });
        while !s.is_cancelled() {
            tokio::task::yield_now().await;
        }
        bank.notify_one();
        assert!(matches!(
            submit.await.unwrap(),
            Err(CoreError::SessionClosed)
        ));
        cancel.await.unwrap();
        assert_eq!(*saw_cancel.lock().unwrap(), Some(true));
        assert_eq!(stored_accounts(&vault), 0);
    })
    .await
    .expect("the cancel must not wait for the running step");
}

/// Logs in, then fails the fetch; `keep` is the state it hands back for a failed fetch.
struct FailingFetch {
    keep: Option<&'static str>,
}

#[async_trait]
impl BankConnector for FailingFetch {
    async fn begin(&mut self, _ctx: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Err(CoreError::protocol("no login challenge"))
    }
    async fn fetch(&mut self, _ctx: &ConnectContext) -> CoreResult<FetchResult> {
        Err(CoreError::Bank {
            code: "FinTS".into(),
            message: "nothing was read".into(),
        })
    }
    fn state_after_failed_fetch(&self) -> Option<SecretJson> {
        self.keep.map(|s| SecretJson::from_text(s.into()))
    }
}

fn failing_session(keep: Option<&'static str>) -> (SyncSession, Arc<Vault>, i64) {
    let (vault, connection_id) = test_vault();
    let ctx = ConnectContext {
        connection_id,
        since: "2026-01-01".into(),
        ..Default::default()
    };
    let s = SyncSession::new(
        vault.clone(),
        ConnectorKind::FinTsGeneric,
        Box::new(FailingFetch { keep }),
        ctx,
        None,
    );
    (s, vault, connection_id)
}

fn stored_state(vault: &Vault, connection_id: i64) -> String {
    vault
        .db()
        .unwrap()
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1",
            [connection_id],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn a_failed_fetch_keeps_the_state_its_connector_hands_back() {
    // #1828: a bank that wants a TAN for every job fails the sync; what the connector learned
    // (the jobs to leave out next time) must not be lost with the error
    let (s, vault, connection_id) = failing_session(Some(r#"{"sca_seen":["HKSAL"]}"#));
    s.set_quiet();
    let e = s.start().await.unwrap_err();
    assert!(e.to_string().contains("nothing was read"), "{e}");
    assert_eq!(
        stored_state(&vault, connection_id),
        r#"{"sca_seen":["HKSAL"]}"#
    );
    // no sync was done: the login does not count as freshly synced
    assert_eq!(stored_accounts(&vault), 0);
}

#[tokio::test]
async fn a_failed_fetch_does_not_bring_back_the_state_of_a_deleted_login() {
    let (s, vault, connection_id) = failing_session(Some(r#"{"sca_seen":["HKSAL"]}"#));
    s.set_quiet();
    vault.delete_bank_connection(connection_id).unwrap();
    assert!(s.start().await.is_err());
    assert_eq!(stored_state(&vault, connection_id), "{}");
}

#[tokio::test]
async fn a_failed_fetch_without_news_leaves_the_stored_state_alone() {
    let (s, vault, connection_id) = failing_session(None);
    s.set_quiet();
    assert!(s.start().await.is_err());
    assert_eq!(stored_state(&vault, connection_id), "{}");
}

/// Hands back a state with a TAN device name; the user empties the field while it fetches.
struct EmptiedWhileFetching {
    vault: Arc<Vault>,
    fails: bool,
}

const STATE_WITH_TAN_MEDIUM: &str = r#"{"system_id":"123","sec_func":"946","tan_method_name":"","tan_medium":"Altes Telefon","versions":{},"tan_required":{}}"#;

#[async_trait]
impl BankConnector for EmptiedWhileFetching {
    async fn begin(&mut self, _ctx: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Err(CoreError::protocol("no login challenge"))
    }
    async fn fetch(&mut self, ctx: &ConnectContext) -> CoreResult<FetchResult> {
        let key = format!("fints.tan_medium.{}", ctx.connection_id);
        if ctx.settings.contains_key(&key) {
            self.vault.set_setting(key, String::new()).unwrap();
        }
        if self.fails {
            return Err(CoreError::protocol("nothing was read"));
        }
        Ok(FetchResult {
            state: Some(SecretJson::from_text(STATE_WITH_TAN_MEDIUM.into())),
            ..Default::default()
        })
    }
    fn state_after_failed_fetch(&self) -> Option<SecretJson> {
        Some(SecretJson::from_text(STATE_WITH_TAN_MEDIUM.into()))
    }
}

#[tokio::test]
async fn a_tan_medium_emptied_during_the_fetch_does_not_come_back_with_its_state() {
    for fails in [false, true] {
        // never entered: the bank's own name for the device stays (#3714)
        for (entered, kept) in [(true, false), (false, true)] {
            let (vault, connection_id) = test_vault();
            let key = format!("fints.tan_medium.{connection_id}");
            let mut ctx = ConnectContext {
                connection_id,
                since: "2026-01-01".into(),
                ..Default::default()
            };
            if entered {
                vault
                    .set_setting(key.clone(), "Altes Telefon".into())
                    .unwrap();
                ctx.settings
                    .insert(key, SecretString::new("Altes Telefon".into()));
            }
            let connector = EmptiedWhileFetching {
                vault: vault.clone(),
                fails,
            };
            let s = SyncSession::new(
                vault.clone(),
                ConnectorKind::FinTsGeneric,
                Box::new(connector),
                ctx,
                None,
            );
            s.set_quiet();
            assert_eq!(s.start().await.is_err(), fails);
            let state = stored_state(&vault, connection_id);
            assert!(state.contains(r#""system_id":"123""#), "{state}");
            assert_eq!(
                state.contains("Altes Telefon"),
                kept,
                "fails {fails}, entered {entered}: {state}"
            );
        }
    }
}

/// A login of `kind` with neither login name nor password: `begin` refuses it
/// before it sends anything, so a test sees whether the session called it.
fn code_login(kind: ConnectorKind) -> (Arc<Vault>, i64) {
    let (vault, _) = test_vault();
    let id = vault
        .add_bank_connection(kind, String::new(), String::new())
        .unwrap();
    (vault, id)
}

#[tokio::test]
async fn an_automatic_sync_does_not_log_in_where_every_login_sends_a_code() {
    // #2382: the bank's SMS for a sync nobody can answer
    for kind in [ConnectorKind::AyvensBank, ConnectorKind::Bhw] {
        let (vault, id) = code_login(kind);
        let s = vault.begin_quiet_sync(id, String::new(), false).unwrap();
        assert!(
            matches!(s.start().await, Ok(SyncStep::NeedsChallenge { .. })),
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn a_manual_sync_logs_in_where_every_login_sends_a_code() {
    for kind in [ConnectorKind::AyvensBank, ConnectorKind::Bhw] {
        let (vault, id) = code_login(kind);
        let s = vault.begin_sync(id, String::new(), false).unwrap();
        // `begin` ran and refused the empty login
        assert!(
            matches!(s.start().await, Err(CoreError::Authentication { .. })),
            "{kind:?}"
        );
    }
}

/// Delivers the given documents as (bytes, account ref).
struct Delivering(Vec<(&'static str, &'static str)>);

#[async_trait]
impl BankConnector for Delivering {
    async fn begin(&mut self, _ctx: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Ready)
    }
    async fn respond(&mut self, _: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        Err(CoreError::protocol("no login challenge"))
    }
    async fn fetch(&mut self, _ctx: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult {
            documents: self
                .0
                .iter()
                .map(|(name, account_ref)| crate::documents::RemoteDocument {
                    account_ref: (*account_ref).into(),
                    booking_external_id: None,
                    doc_type: "kontoauszug".into(),
                    title: (*name).into(),
                    mime_type: "application/pdf".into(),
                    file_name: format!("{name}.pdf"),
                    bytes: name.as_bytes().to_vec(),
                    source_url: format!("test:{name}"),
                    date: "2026-12-01".into(),
                    delivered: String::new(),
                })
                .collect(),
            single_account: true,
            ..Default::default()
        })
    }
}

/// The app's note on documents filed elsewhere must not mix them up with a stored one that
/// only now gets the asked account.
#[tokio::test]
async fn a_statements_fetch_counts_the_new_documents_not_on_the_asked_account() {
    const ASKED: &str = "DE89370400440532013000";
    let (vault, connection_id) = test_vault();
    let db = vault.db().unwrap();
    db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
        .unwrap();
    db.execute(
        "INSERT INTO accounts(group_id, connection_id, external_ref, name)
         VALUES (last_insert_rowid(), ?1, ?2, 'Giro')",
        rusqlite::params![connection_id, ASKED],
    )
    .unwrap();
    drop(db);
    let fetch = async |documents: Documents, delivered: Vec<(&'static str, &'static str)>| {
        let ctx = ConnectContext {
            connection_id,
            documents,
            ..Default::default()
        };
        let s = SyncSession::new(
            vault.clone(),
            ConnectorKind::FinTsGeneric,
            Box::new(Delivering(delivered)),
            ctx,
            None,
        );
        match s.start().await.unwrap() {
            SyncStep::Finished { summary } => summary,
            step => panic!("{step:?}"),
        }
    };
    let statements = || Documents::StatementsOnly(ASKED.into());
    fetch(statements(), vec![("notice", "")]).await;
    let s = fetch(
        statements(),
        vec![("notice", ASKED), ("statement", ASKED), ("foreign", "")],
    )
    .await;
    assert_eq!((s.documents_imported, s.documents_elsewhere), (2, 1));
    let s = fetch(
        Documents::On {
            statements: Vec::new(),
            catchup_since: None,
        },
        vec![("later", "")],
    )
    .await;
    assert_eq!((s.documents_imported, s.documents_elsewhere), (1, 0));
}
