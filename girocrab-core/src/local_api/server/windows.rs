//! One listener per Windows user. No configurable path and no TCP fallback.
use super::*;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

struct State {
    vault: Weak<Vault>,
    listener: ListenerSlot,
    stopped: AtomicBool,
    turn: Mutex<Instant>,
}

pub struct LocalApiServer {
    state: Arc<State>,
    runtime: Mutex<Option<Runtime>>,
}

impl LocalApiServer {
    pub fn start(
        vault: Arc<Vault>,
        on_change: Option<Arc<dyn LocalApiListener>>,
    ) -> Result<Arc<Self>, CoreError> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(io_error)?;
        let state = Arc::new(State {
            vault: Arc::downgrade(&vault),
            listener: Arc::new(Mutex::new(on_change)),
            stopped: AtomicBool::new(false),
            turn: Mutex::new(Instant::now()),
        });
        let server = Arc::new(Self {
            state: state.clone(),
            runtime: Mutex::new(Some(runtime)),
        });
        {
            let guard = server.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let runtime = guard.as_ref().unwrap();
            let _context = runtime.enter();
            let first = girocrab_pipe::listen(true).map_err(io_error)?;
            runtime.spawn(accept(first, state));
        }
        Ok(server)
    }

    pub fn set_listener(&self, listener: Option<Arc<dyn LocalApiListener>>) {
        *self
            .state
            .listener
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = listener;
    }

    pub fn stop(&self) {
        self.state.stopped.store(true, Ordering::SeqCst);
        // Cancel pending I/O without waiting on the UI thread for a vault call.
        if let Some(runtime) = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            runtime.shutdown_background();
        }
    }
}

async fn accept(mut pipe: NamedPipeServer, state: Arc<State>) {
    let slots = Arc::new(Semaphore::new(MAX_CLIENTS));
    while !state.stopped.load(Ordering::SeqCst) {
        let connected = pipe.connect().await;
        // Keep ownership of the name even if a client disconnects immediately.
        let next = match girocrab_pipe::listen(false) {
            Ok(next) => next,
            Err(_) => {
                sleep(ACCEPT_BACKOFF).await;
                continue;
            }
        };
        let mut client = std::mem::replace(&mut pipe, next);
        if connected.is_err() {
            continue;
        }
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            let busy = response(Err(ApiError::new(
                ApiErrorCode::Busy,
                "too many connections, try again",
            )));
            let _ = timeout(
                BUSY_WRITE_TIMEOUT,
                client.write_all(format!("{busy}\n").as_bytes()),
            )
            .await;
            continue;
        };
        let state = state.clone();
        tokio::spawn(async move {
            let _slot = slot;
            serve_pipe(client, state).await;
        });
    }
}

// Mio lets queued writes finish after drop. On shutdown a client that never
// reads could then retain the pipe name indefinitely and block the next start.
struct Connection<'a> {
    pipe: NamedPipeServer,
    stopped: &'a AtomicBool,
}

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        if self.stopped.load(Ordering::SeqCst) {
            let _ = self.pipe.disconnect();
        }
    }
}

async fn serve_pipe(pipe: NamedPipeServer, state: Arc<State>) {
    let mut connection = Connection {
        pipe,
        stopped: &state.stopped,
    };
    let mut reader = BufReader::new(&mut connection.pipe);
    while let Ok(Ok([_, ..])) = timeout(IDLE, reader.fill_buf()).await {
        let mut line = Vec::new();
        let mut limited = (&mut reader).take(MAX_LINE as u64 + 1);
        let read = timeout(REQUEST_DEADLINE, limited.read_until(b'\n', &mut line)).await;
        let error = match read {
            Err(_) => Some("request too slow"),
            Ok(Err(_)) => return,
            Ok(Ok(n)) if n > MAX_LINE && line.last() != Some(&b'\n') => Some("request too large"),
            _ => None,
        };
        if let Some(error) = error {
            let text = response(Err(ApiError::invalid(error)));
            let _ = timeout(
                WRITE_TIMEOUT,
                reader.get_mut().write_all(format!("{text}\n").as_bytes()),
            )
            .await;
            return;
        }
        let work = state.clone();
        let result = tokio::task::spawn_blocking(move || {
            let line = line.strip_suffix(b"\n").unwrap_or(&line);
            let (reply, changed) = answer(&work.vault, &work.stopped, &work.turn, line);
            // Even a concurrent stop cannot suppress notification of a committed edit.
            notify(&work.listener, changed);
            reply
        })
        .await;
        let Ok(Some(reply)) = result else { return };
        if state.stopped.load(Ordering::SeqCst) {
            return;
        }
        let client = reader.get_mut();
        let write = async {
            // Mio may queue a write. The next one waits for it to complete.
            client.write_all(reply.as_bytes()).await?;
            client.write_all(b"\n").await
        };
        if !matches!(timeout(WRITE_TIMEOUT, write).await, Ok(Ok(()))) {
            let _ = client.disconnect();
            return;
        }
    }
}
