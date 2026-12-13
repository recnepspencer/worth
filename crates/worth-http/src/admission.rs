use crate::Error;
use http::HeaderMap;
use std::time::Duration;
use worth_query_host::{Home, PrincipalId, PrincipalStatus, PurposeId};

/// Verify the credential (including any origin policy) and return its stable
/// registration key (at most 256 bytes). None means missing or invalid credentials.
pub trait HttpAuthenticator: Send + Sync + 'static {
    fn authenticate(&self, headers: &HeaderMap) -> Option<Vec<u8>>;

    /// The purpose the credential just verified acts for, in every request
    /// and stream opened under it. Rights bound to a purpose open only under
    /// it, so decide it as the key is decided, from what was verified.
    fn purpose(&self, _headers: &HeaderMap) -> Option<PurposeId> {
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

pub(crate) fn authenticate<P>(
    home: &Home<P>,
    auth: &dyn HttpAuthenticator,
    headers: &HeaderMap,
) -> Result<Box<[u8]>, Error> {
    let key = auth
        .authenticate(headers)
        .filter(|k| k.len() <= 256)
        .ok_or(Error::Unauthorized)?;
    active(home, &key)?;
    Ok(key.into_boxed_slice())
}

/// Recheck at dispatch too. A body or upgraded connection can outlive
/// the principal's active standing at HTTP admission.
pub(crate) fn active<P>(home: &Home<P>, key: &[u8]) -> Result<PrincipalId, Error> {
    let (id, status) = home.governance().find_principal(key)?;
    if status != PrincipalStatus::Active {
        return Err(Error::Unauthorized);
    }
    Ok(id)
}
