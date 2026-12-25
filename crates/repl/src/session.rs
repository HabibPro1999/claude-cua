//! The session as the rest of the program uses it: calls go in one at a time, and come back
//! in time whatever the code does.

use crate::{
    engine::{self, Command, Ended},
    output::{Collector, Output},
};
use std::{fmt, pin::Pin, sync::Arc, sync::atomic::AtomicBool, sync::atomic::Ordering, thread, time::Duration};
use tokio::sync::{Mutex, mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

/// How long stopped code may take to notice, before it is interrupted where it is.
const NOTICE: Duration = Duration::from_millis(300);
/// The engine's own limit for deep recursion is below this.
const STACK: usize = 16 * 1024 * 1024;

/// What a [`Host`] answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// Data, which arrives as a JavaScript value.
    Json(serde_json::Value),
    /// Bytes, which arrive as a `Uint8Array`.
    Bytes(Vec<u8>),
}

/// The answer of a [`Host`], or a message for the error that the code gets.
pub type HostFuture = Pin<Box<dyn Future<Output = Result<Reply, String>> + Send>>;

/// What the code can do besides computing.
pub trait Host: Send + Sync + 'static {
    /// JavaScript for a function that defines the globals of the session. It gets an object
    /// with `request(json)`, `peek(json)`, `write(text, isObservation)`, `inspect(value)` and
    /// `sleep(ms)`.
    fn globals(&self) -> &str;

    /// Answer `peek(json)` at once, with what is known already.
    ///
    /// # Errors
    /// With a message for the error that the code gets.
    fn peek(&self, request: serde_json::Value) -> Result<serde_json::Value, String>;

    /// Do what `request(json)` asks for. The future is dropped when the call is stopped.
    fn call(self: Arc<Self>, request: serde_json::Value) -> HostFuture;
}

/// Why there is no session.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The operating system has no thread for it.
    #[error("the JavaScript session could not start: {0}")]
    Thread(#[from] std::io::Error),
    /// The engine did not start, or its own code is wrong.
    #[error("the JavaScript session could not start: {0}")]
    Engine(String),
    /// The session has ended.
    #[error("the JavaScript session is closed")]
    Closed,
}

/// Why a call is stopped.
#[derive(Clone, Copy, Debug)]
enum Reason {
    Timeout(Duration),
    Cancelled,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout(limit) => write!(f, "js execution timed out after {} ms", limit.as_millis()),
            Self::Cancelled => f.write_str("js call cancelled"),
        }
    }
}

/// A JavaScript session.
#[derive(Debug)]
pub struct Session {
    commands: mpsc::UnboundedSender<Command>,
    /// Closed while a call is being stopped: everything that waits then fails.
    gate: watch::Sender<bool>,
    interrupt: Arc<AtomicBool>,
    /// Calls run one at a time, in the order in which they came.
    turn: Mutex<()>,
}

impl Session {
    /// Start a session. What it asks the host for runs on the current Tokio runtime.
    ///
    /// # Errors
    /// When the engine does not start.
    pub async fn start(host: Arc<dyn Host>) -> Result<Self, SessionError> {
        let (commands, received) = mpsc::unbounded_channel();
        let (gate, _) = watch::channel(false);
        let interrupt = Arc::new(AtomicBool::new(false));
        let world = engine::World { host, runtime: tokio::runtime::Handle::current(), gate: gate.clone(), interrupt: interrupt.clone() };
        let (started, ready) = oneshot::channel();
        thread::Builder::new().name("javascript".to_owned()).stack_size(STACK).spawn(move || engine::run(world, received, started))?;
        ready.await.map_err(|_| SessionError::Closed)?.map_err(SessionError::Engine)?;
        Ok(Self { commands, gate, interrupt, turn: Mutex::new(()) })
    }

    /// Run code after the calls before it, for at most `limit`.
    ///
    /// # Errors
    /// When the session has ended. An error of the code is part of the output.
    pub async fn run(&self, code: &str, limit: Duration, cancelled: CancellationToken) -> Result<Output, SessionError> {
        let _turn = tokio::select! {
            biased;
            () = cancelled.cancelled() => {
                let message = format!("Error: {} before it started.", Reason::Cancelled);
                return Ok(Collector::default().finish(Err(message)));
            }
            turn = self.turn.lock() => turn,
        };
        let (done, mut ended) = oneshot::channel();
        self.commands.send(Command::Run { code: code.to_owned(), done }).map_err(|_| SessionError::Closed)?;
        let reason = tokio::select! {
            ended = &mut ended => return ended.map(|ended| ended.collector.finish(ended.result)).map_err(|_| SessionError::Closed),
            () = tokio::time::sleep(limit) => Reason::Timeout(limit),
            () = cancelled.cancelled() => Reason::Cancelled,
        };
        let ended = self.stop(ended).await?;
        let error = if ended.is_reset {
            format!("Error: {reason}; session reset (bindings are gone, browser tabs stay open: use cua.listTabs() and cua.getTab()).")
        } else {
            format!("Error: {reason}. The running code was stopped; bindings are kept.")
        };
        Ok(ended.collector.finish(Err(error)))
    }

    /// End the running call: first everything it waits for, then the code itself.
    async fn stop(&self, mut ended: oneshot::Receiver<Ended>) -> Result<Ended, SessionError> {
        self.gate.send_replace(true);
        let ended = self.insist(&mut ended).await;
        self.gate.send_replace(false);
        ended.map_err(|_| SessionError::Closed)
    }

    /// Wait for an answer, and interrupt the code when it keeps the engine from giving one.
    async fn insist<T>(&self, answer: &mut oneshot::Receiver<T>) -> Result<T, oneshot::error::RecvError> {
        if let Ok(answer) = tokio::time::timeout(NOTICE, &mut *answer).await {
            return answer;
        }
        self.interrupt.store(true, Ordering::Relaxed);
        let answer = answer.await;
        self.interrupt.store(false, Ordering::Relaxed);
        answer
    }

    /// Forget all bindings.
    ///
    /// # Errors
    /// When the session has ended.
    pub async fn reset(&self) -> Result<(), SessionError> {
        let _turn = self.turn.lock().await;
        let (done, mut ended) = oneshot::channel();
        self.commands.send(Command::Reset { done }).map_err(|_| SessionError::Closed)?;
        self.insist(&mut ended).await.map_err(|_| SessionError::Closed)?.map_err(SessionError::Engine)
    }
}
