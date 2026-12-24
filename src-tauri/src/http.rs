//! One shared HTTP client for the plain `GET`/`POST` calls to stores and APIs.
//!
//! `crate::http::agent().get()` builds a fresh agent on every call, with no timeout at all:
//! a stalled connection blocked its thread forever (a GOG download could not
//! be cancelled, and a stalled call kept the self-updater waiting on the
//! long-task guard). This agent reuses connections and gives up on a server
//! that stops answering, while still allowing a large download to take as
//! long as it needs as long as bytes keep arriving.

use std::sync::OnceLock;
use std::time::Duration;

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::config::Config::builder()
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                // A stall timeout, not a total one: resets on every read.
                .timeout_per_read(Some(Duration::from_secs(60)))
                .build(),
        )
    })
}
