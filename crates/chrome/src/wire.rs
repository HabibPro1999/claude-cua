//! The connection to a native host of the extension. One frame is the length of a message in
//! four bytes, in the byte order of the machine, and the message, which is JSON-RPC.

use crate::error::{ChromeError, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use std::{
    borrow::Cow,
    collections::HashMap,
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{mpsc, oneshot},
};
use tokio_util::task::AbortOnDropHandle;

/// The native host sends nothing larger.
const MAX_FRAME: usize = 64 * 1024 * 1024;

/// Gets every notification, in its order among the answers.
pub(crate) trait Listener: Send + Sync + 'static {
    fn notified(&self, method: &str, params: &RawValue);
}

/// Whose request it is. The extension groups the tabs of a session.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Caller<'a> {
    pub session_id: &'a str,
    pub turn_id: &'a str,
}

type Answer = Result<Box<RawValue>, String>;

/// Who waits for which answer. There is no map any more when the connection is closed.
#[derive(Debug)]
struct Waiting(Mutex<Option<HashMap<u64, oneshot::Sender<Answer>>>>);

impl Waiting {
    fn lock(&self) -> MutexGuard<'_, Option<HashMap<u64, oneshot::Sender<Answer>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug)]
pub(crate) struct Connection {
    frames: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Arc<Waiting>,
    next_id: Mutex<u64>,
    _reader: AbortOnDropHandle<()>,
}

#[derive(Serialize)]
struct Request<'a, P> {
    jsonrpc: &'static str,
    id: u64,
    method: &'a str,
    params: Params<'a, P>,
}

#[derive(Serialize)]
struct Params<'a, P> {
    #[serde(flatten)]
    caller: &'a Caller<'a>,
    #[serde(flatten)]
    own: &'a P,
}

/// An answer or a notification. The host passes the answers of clients that are gone to
/// everybody: their ids are texts, and they are no message of this kind.
#[derive(Deserialize)]
struct Message<'a> {
    id: Option<u64>,
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    error: Option<Failure>,
}

#[derive(Deserialize)]
struct Failure {
    message: String,
}

impl Failure {
    /// What Chrome itself says is JSON inside the message.
    fn text(self) -> String {
        serde_json::from_str::<Self>(&self.message).map_or(self.message, |inner| inner.message)
    }
}

impl Connection {
    pub(crate) async fn open(socket: &Path, listener: Arc<dyn Listener>) -> io::Result<Self> {
        let (input, output) = UnixStream::connect(socket).await?.into_split();
        let (frames, written) = mpsc::unbounded_channel();
        let waiting = Arc::new(Waiting(Mutex::new(Some(HashMap::new()))));
        tokio::spawn(write(output, written));
        let answers = waiting.clone();
        let reader = tokio::spawn(async move {
            // The host is gone, or what it says makes no sense any more.
            let _ = read(input, &answers, &*listener).await;
            answers.lock().take();
        });
        Ok(Self { frames, waiting, next_id: Mutex::new(1), _reader: AbortOnDropHandle::new(reader) })
    }

    pub(crate) fn is_open(&self) -> bool {
        self.waiting.lock().is_some()
    }

    pub(crate) async fn request<T: DeserializeOwned>(
        &self,
        caller: &Caller<'_>,
        method: &str,
        params: &impl Serialize,
        limit: Duration,
    ) -> Result<T> {
        let answer = self.send(caller, method, params)?;
        let answer = tokio::time::timeout(limit, answer)
            .await
            .map_err(|_| ChromeError::Timeout { method: method.to_owned(), limit })?
            .map_err(|_| ChromeError::Closed)?
            .map_err(ChromeError::Refused)?;
        serde_json::from_str(answer.get()).map_err(|error| ChromeError::Answer { method: method.to_owned(), error })
    }

    fn send(&self, caller: &Caller<'_>, method: &str, own: &impl Serialize) -> Result<oneshot::Receiver<Answer>> {
        let id = {
            let mut next_id = self.next_id.lock().unwrap_or_else(PoisonError::into_inner);
            *next_id += 1;
            *next_id
        };
        let request = Request { jsonrpc: "2.0", id, method, params: Params { caller, own } };
        let mut frame = vec![0; 4];
        serde_json::to_writer(&mut frame, &request).map_err(ChromeError::Request)?;
        let length = u32::try_from(frame.len() - 4).map_err(|_| ChromeError::TooLarge)?;
        frame[..4].copy_from_slice(&length.to_ne_bytes());

        let (answered, answer) = oneshot::channel();
        self.waiting.lock().as_mut().ok_or(ChromeError::Closed)?.insert(id, answered);
        self.frames.send(frame).map_err(|_| ChromeError::Closed)?;
        Ok(answer)
    }
}

async fn write(mut output: OwnedWriteHalf, mut frames: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(frame) = frames.recv().await {
        if output.write_all(&frame).await.is_err() {
            break;
        }
    }
}

async fn read(mut input: OwnedReadHalf, waiting: &Waiting, listener: &dyn Listener) -> io::Result<()> {
    loop {
        let mut length = [0; 4];
        input.read_exact(&mut length).await?;
        let length = usize::try_from(u32::from_ne_bytes(length)).map_err(io::Error::other)?;
        if length > MAX_FRAME {
            return Err(io::Error::other("the frame is too large"));
        }
        let mut frame = vec![0; length];
        input.read_exact(&mut frame).await?;
        let Ok(message) = serde_json::from_slice::<Message>(&frame) else { continue };
        match message {
            Message { id: None, method: Some(method), params: Some(params), .. } => listener.notified(&method, params),
            Message { id: Some(id), error, result, .. } => {
                let answer = match (error, result) {
                    (Some(failure), _) => Err(failure.text()),
                    (None, result) => Ok(result.unwrap_or(RawValue::NULL).to_owned()),
                };
                if let Some(answered) = waiting.lock().as_mut().and_then(|waiting| waiting.remove(&id)) {
                    // Nobody waits any more when the call was stopped.
                    let _ = answered.send(answer);
                }
            }
            Message { .. } => {}
        }
    }
}
