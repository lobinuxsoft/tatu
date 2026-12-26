//! The one way Tatu talks to the network.
//!
//! **The timeout rule.** Only silence ends a call. [`IDLE`] starts counting
//! when nothing arrives (no connection, no answer, no data) and starts over
//! from zero with everything that does arrive, so a slow download goes on
//! for as long as data flows. Sending has no limit, and there is no limit on
//! the total. It is set once, in [`config`]; every client comes from here
//! ([`agent`], [`ipv4_agent`], [`session`]), and no other crate depends on
//! `ureq`, so nobody can build one with other numbers.
//!
//! **Cancelling.** A [`Cancel`] is handed to each download. Connecting and
//! reading happen on a thread of their own while the caller watches the
//! signal ([`run`], [`json`], [`fetch`], [`stream`]), so Cancel answers at
//! once, also while the connection is still opening. The thread left behind
//! never touches the caller's files: it ends on its next read, or when the
//! silence rule ends it.
//!
//! **The notice.** Both endings are a [`NetError`] with one wording for the
//! whole app; [`explain`] keeps it free of each caller's own prefix.
//!
//! Retrying is left to the callers. What a retry needs is here:
//! [`NetError::Status`] and [`NetError::Silent`] tell what is worth another
//! try, and [`Cancel::sleep`] is a wait that Cancel cuts short.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use ureq::config::{Config, IpFamily};

pub use ureq::{Agent, Error as HttpError};

pub type Response = ureq::http::Response<ureq::Body>;

/// How long the other side may stay silent. See the crate docs.
pub const IDLE: Duration = Duration::from_secs(60);

/// How often a waiting caller looks at its [`Cancel`].
const POLL: Duration = Duration::from_millis(50);

/// Most bytes handed over at a time by [`stream`].
const CHUNK: usize = 128 * 1024;

/// The rule, in the only place it is written down.
fn config(idle: Duration, family: IpFamily, user_agent: Option<&str>) -> Config {
    let builder = Config::builder()
        // Waiting for the name to resolve and the connection to open.
        .timeout_resolve(Some(idle))
        .timeout_connect(Some(idle))
        // Every read gets the whole time again, including the wait for the
        // answer. No limit on writes, the body or the call as a whole.
        .timeout_per_read(Some(idle))
        .ip_family(family);
    match user_agent {
        Some(ua) => builder.user_agent(ua).build(),
        None => builder.build(),
    }
}

/// The client for everything that needs nothing special. Shared, so
/// connections are reused.
pub fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| Agent::new_with_config(config(IDLE, IpFamily::Any, None)))
}

/// [`agent`], over IPv4 only. For hosts confirmed live to fail on a network
/// with a broken IPv6 route (Epic, Steam's runtime repo): `ureq` only tries
/// the next address after a refusal or a timeout, not after "host
/// unreachable", so the good IPv4 address behind it was never tried.
pub fn ipv4_agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| Agent::new_with_config(config(IDLE, IpFamily::Ipv4Only, None)))
}

/// A client of its own: its `User-Agent` on every call, and a cookie jar
/// nobody else shares (a PCGamingWiki login lives in it).
pub fn session(user_agent: &str) -> Agent {
    Agent::new_with_config(config(IDLE, IpFamily::Any, Some(user_agent)))
}

/// Why a call ended without its answer. [`Self::Cancelled`] and
/// [`Self::Silent`] are shown to the user as they are.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NetError {
    #[error("Descarga cancelada")]
    Cancelled,
    #[error(
        "El servidor no mandó nada en {} segundos, así que corté la conexión. Revisá tu internet y probá de nuevo",
        IDLE.as_secs()
    )]
    Silent,
    /// The server answered with an error status.
    #[error("http status: {0}")]
    Status(u16),
    #[error("{0}")]
    Failed(String),
}

impl NetError {
    /// Says what was being done, except in the two notices, which read the
    /// same everywhere.
    #[must_use]
    pub fn context(self, what: &str) -> Self {
        match self {
            Self::Cancelled | Self::Silent => self,
            Self::Status(_) | Self::Failed(_) => Self::Failed(format!("{what}: {self}")),
        }
    }
}

impl From<HttpError> for NetError {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Timeout(_) => Self::Silent,
            HttpError::Io(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                Self::Silent
            }
            HttpError::StatusCode(code) => Self::Status(code),
            other => Self::Failed(other.to_string()),
        }
    }
}

/// For the callers whose errors are strings.
impl From<NetError> for String {
    fn from(e: NetError) -> Self {
        e.to_string()
    }
}

/// [`NetError::context`] as text, for callers whose errors are strings.
pub fn explain(what: &str, error: impl Into<NetError>) -> String {
    error.into().context(what).to_string()
}

/// The stop signal of one download. Clones share it: the Cancel button holds
/// one, the download another.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// `Err` once cancelled, to stop between steps with `?`.
    pub fn check(&self) -> Result<(), NetError> {
        if self.is_cancelled() {
            return Err(NetError::Cancelled);
        }
        Ok(())
    }

    /// Waits `total`, or until cancelled.
    pub fn sleep(&self, total: Duration) -> Result<(), NetError> {
        let started = Instant::now();
        loop {
            self.check()?;
            let left = total.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(POLL));
        }
    }
}

/// `url` with a plain GET, for [`fetch`] and [`stream`].
pub fn get(
    agent: &Agent,
    url: &str,
) -> impl FnOnce() -> Result<Response, HttpError> + Send + 'static + use<> {
    let agent = agent.clone();
    let url = url.to_string();
    move || agent.get(&url).call()
}

/// Does `work` on a thread of its own and waits for it, or for `cancel`.
/// Cancelled, the work is left to end by itself: don't give it anything that
/// must not happen after Cancel.
pub fn run<T: Send + 'static>(
    cancel: &Cancel,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, NetError> {
    cancel.check()?;
    let (tx, rx) = mpsc::sync_channel(1);
    spawn(move || {
        let _ = tx.send(work());
    })?;
    wait(&rx, cancel)
}

/// The answer to the request `open` makes, read as JSON.
pub fn json<T: DeserializeOwned + Send + 'static>(
    cancel: &Cancel,
    open: impl FnOnce() -> Result<Response, HttpError> + Send + 'static,
) -> Result<T, NetError> {
    let answer = run(cancel, move || {
        open().and_then(|response| response.into_body().read_json())
    })?;
    Ok(answer?)
}

/// The whole body of the answer, in memory. More than `limit` bytes is an
/// error.
pub fn fetch(
    cancel: &Cancel,
    limit: u64,
    open: impl FnOnce() -> Result<Response, HttpError> + Send + 'static,
) -> Result<Vec<u8>, NetError> {
    let mut bytes = Vec::new();
    stream(cancel, open, |chunk| {
        if (bytes.len() + chunk.len()) as u64 > limit {
            return Err(NetError::Failed(format!(
                "la respuesta pasa el límite de {limit} bytes"
            )));
        }
        bytes.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(bytes)
}

/// Hands the body to `sink` as it arrives, on the caller's thread. An error
/// from `sink` ends the download.
pub fn stream<E: From<NetError>>(
    cancel: &Cancel,
    open: impl FnOnce() -> Result<Response, HttpError> + Send + 'static,
    mut sink: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    // Cancelled before it starts: nothing is opened.
    cancel.check()?;
    // A few chunks of slack, so a slow disk holds the network back instead
    // of filling the memory.
    let (tx, rx) = mpsc::sync_channel(4);
    spawn(move || pump(open, &tx))?;
    loop {
        let chunk = wait(&rx, cancel)??;
        if chunk.is_empty() {
            return Ok(());
        }
        sink(&chunk)?;
    }
}

/// The reading side of [`stream`]. An empty chunk is the end of the body.
fn pump(
    open: impl FnOnce() -> Result<Response, HttpError>,
    tx: &SyncSender<Result<Vec<u8>, NetError>>,
) {
    let mut body = match open() {
        Ok(response) => response.into_body().into_reader(),
        Err(e) => {
            let _ = tx.send(Err(e.into()));
            return;
        }
    };
    let mut buf = vec![0u8; CHUNK];
    loop {
        let read = match body.read(&mut buf) {
            Ok(n) => Ok(buf.get(..n).unwrap_or_default().to_vec()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => Err(NetError::from(HttpError::from(e))),
        };
        let last = !matches!(&read, Ok(chunk) if !chunk.is_empty());
        // A failed send means nobody is receiving anymore: cancelled.
        if tx.send(read).is_err() || last {
            return;
        }
    }
}

fn spawn(work: impl FnOnce() + Send + 'static) -> Result<(), NetError> {
    std::thread::Builder::new()
        .name("tatu-net".to_string())
        .spawn(work)
        .map(|_| ())
        .map_err(|e| NetError::Failed(e.to_string()))
}

fn wait<T>(rx: &Receiver<T>, cancel: &Cancel) -> Result<T, NetError> {
    loop {
        cancel.check()?;
        match rx.recv_timeout(POLL) {
            Ok(value) => return Ok(value),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(NetError::Failed("la conexión se cortó".to_string()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
