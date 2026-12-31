use crate::{AuthenticatedCaller, Error};
use http::HeaderMap;
use std::time::Duration;
use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::Home;

pub trait HttpAuthenticator: Send + Sync + 'static {
    /// Verify the credential, including any origin policy, at the home's
    /// time. None means missing or invalid credentials.
    fn authenticate(&self, headers: &HeaderMap, now: Timestamp) -> Option<AuthenticatedCaller>;

    /// Whether a caller already verified may still act. This runs on the
    /// reactor before every dispatch and write, so answer from memory. An
    /// idle stream notices an ended session at its next keepalive, within
    /// the configured keepalive interval. Expiry is enforced whatever this returns.
    fn is_session_active(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        caller.is_unexpired(now)
    }

    /// The next instant at which [`is_session_active`](Self::is_session_active)
    /// may turn false with no request or write to prompt it. An idle stream
    /// is checked again at that instant, as at its expiry. Answer from
    /// memory; a later answer after a refresh moves the check later.
    fn standing_deadline(
        &self,
        _caller: &AuthenticatedCaller,
        _now: Timestamp,
    ) -> Option<Timestamp> {
        None
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackpressurePolicy {
    CoalesceOrReset,
    DisconnectSlowConsumer,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct HttpLimits {
    pub max_connections: u32,
    pub max_concurrent_requests: u32,
    /// Per-reactor worker ceiling, also bounded by request admission.
    pub protocol_handlers: usize,
    pub keepalive_timeout: Duration,
    pub max_header_bytes: usize,
    pub max_headers: usize,
    pub max_body_bytes: usize,
    /// Decoded multipart request or cumulative resumable file size.
    pub max_upload_bytes: usize,
    pub max_queued_frames: usize,
    pub max_queued_bytes: usize,
    pub write_timeout: Duration,
    pub read_timeout: Duration,
    pub backpressure: BackpressurePolicy,
}

impl Default for HttpLimits {
    fn default() -> Self {
        Self {
            max_connections: 256,
            max_concurrent_requests: 64,
            protocol_handlers: std::thread::available_parallelism()
                .map_or(2, usize::from)
                .clamp(2, 16),
            keepalive_timeout: Duration::from_secs(30),
            max_headers: 64,
            max_header_bytes: 16384,
            max_body_bytes: 1024 * 1024,
            max_upload_bytes: 1024 * 1024 * 1024,
            max_queued_frames: 16,
            max_queued_bytes: 256 * 1024,
            write_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(15),
            backpressure: BackpressurePolicy::CoalesceOrReset,
        }
    }
}

/// Recheck at dispatch too. A body or upgraded connection can outlive
/// the principal's active standing at HTTP admission.
pub(crate) fn active<P: worth_query_decl::WorthProgram>(
    home: &Home<P>,
    auth: &dyn HttpAuthenticator,
    caller: &AuthenticatedCaller,
) -> Result<EntityId, Error> {
    let now = home.clock()?;
    if !auth.is_session_active(caller, now) {
        return Err(Error::Unauthorized);
    }
    caller.principal_in(home, now)
}
