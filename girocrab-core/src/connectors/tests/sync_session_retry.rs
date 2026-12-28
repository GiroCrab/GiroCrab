//! A network error on the status poll of a pending decoupled approval must not close the
//! login: the bank still waits for its approval in the app, and the next `poll` asks again.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use async_trait::async_trait;

use super::*;
use crate::vault::Vault;

struct PushThenReady {
    polls: usize,
    finished: Arc<AtomicBool>,
}

fn push_challenge() -> Challenge {
    Challenge {
        kind: ChallengeKind::DecoupledPush,
        title: "Bitte in der Banking-App freigeben".into(),
        message: String::new(),
        method_name: "pushTAN".into(),
        redirect_url: None,
        image: None,
        expires_in_seconds: Some(300),
        poll_interval_seconds: 2,
    }
}

#[async_trait]
impl BankConnector for PushThenReady {
    async fn begin(&mut self, _ctx: &ConnectContext) -> CoreResult<Phase> {
        Ok(Phase::Pending(push_challenge()))
    }
    async fn respond(
        &mut self,
        _ctx: &ConnectContext,
        response: ChallengeResponse,
    ) -> CoreResult<Phase> {
        match response {
            ChallengeResponse::Poll => {
                self.polls += 1;
                if self.polls == 1 {
                    return Err(CoreError::Network {
                        message: "error sending request: tcp connect error: deadline has elapsed"
                            .into(),
                    });
                }
                Ok(Phase::Ready)
            }
            _ => Err(CoreError::protocol("only a poll is expected here")),
        }
    }
    async fn fetch(&mut self, _ctx: &ConnectContext) -> CoreResult<FetchResult> {
        Ok(FetchResult::default())
    }
    async fn finish(&mut self, _ctx: &ConnectContext) {
        self.finished.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn a_network_error_on_the_status_poll_keeps_the_login_session() {
    let dir = crate::test_support::thread_temp_path("gc-sync-retry");
    std::fs::create_dir_all(&dir).unwrap();
    let vault = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
    let connection_id = vault
        .add_bank_connection(ConnectorKind::FinTsGeneric, String::new(), "login".into())
        .unwrap();
    let finished = Arc::new(AtomicBool::new(false));
    let ctx = ConnectContext {
        connection_id,
        since: "2026-01-01".into(),
        ..Default::default()
    };
    let s = SyncSession::new(
        vault.clone(),
        ConnectorKind::FinTsGeneric,
        Box::new(PushThenReady {
            polls: 0,
            finished: finished.clone(),
        }),
        ctx,
        None,
    );

    let step = s.start().await.unwrap();
    assert!(matches!(step, SyncStep::StillWaiting { .. }), "{step:?}");
    let err = s.poll().await.unwrap_err();
    assert!(matches!(err, CoreError::Network { .. }), "{err:?}");
    assert!(
        !finished.load(Ordering::SeqCst),
        "the login dialog was closed on a network error"
    );

    // Der nächste Poll findet die Sitzung noch offen und schließt den Lauf ab.
    let step = s.poll().await.unwrap();
    assert!(matches!(step, SyncStep::Finished { .. }), "{step:?}");
    assert!(finished.load(Ordering::SeqCst));
}
