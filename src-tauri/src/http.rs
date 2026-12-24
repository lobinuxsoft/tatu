//! One shared HTTP client for the plain `GET`/`POST` calls to stores and APIs.
//!
//! `ureq::get()` builds a fresh agent on every call, with no timeout at all:
//! a stalled connection blocked its thread forever (a GOG download could not
//! be cancelled, and a stalled call kept the self-updater waiting on the
//! long-task guard). This agent reuses connections and gives up only on a
//! peer that has gone silent: see [`IDLE`].

use std::sync::OnceLock;
use std::time::Duration;

/// The one timeout TATU uses for network calls: how long the other side may
/// stay silent. It starts when nothing arrives (no connection, no answer, no
/// data) and starts over from zero with every byte that does arrive, so a
/// slow download keeps going as long as data flows. Sending has no limit: a
/// request or upload is sent until it is done.
pub const IDLE: Duration = Duration::from_secs(60);

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::config::Config::builder()
                // Waiting for the connection to open.
                .timeout_connect(Some(IDLE))
                // Every read, including waiting for the answer and the TLS
                // handshake, gets IDLE again from zero.
                .timeout_per_read(Some(IDLE))
                .build(),
        )
    })
}
