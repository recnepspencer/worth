use crate::Error;
use http::HeaderMap;
use std::time::Duration;
use worth_query_host::{Home, PrincipalId, PrincipalStatus, PurposeId, Timestamp};

/// What one verified credential stands for, decided in a single step.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatedCaller {
    /// The stable registration key in the home's directory, at most 256 bytes.
    pub principal_key: Box<[u8]>,
    /// The purpose the credential acts for, in every request and stream
    /// opened under it. Rights bound to a purpose open only under it.
    pub purpose: Option<PurposeId>,
    /// The login this credential belongs to, when one login can end
    /// without suspending the principal.
    pub session_id: Option<[u8; 16]>,
    /// From this instant on the home's clock the credential is refused and
    /// its open streams are revoked.
    pub expires_at: Option<Timestamp>,
    /// What the authenticator that admitted the credential judges again
    /// before each dispatch, carried here so it keeps no copy. The home
    /// never reads it.
    pub standing: Option<CredentialStanding>,
}

/// The verified facts an authenticator's later standing checks read: the
/// key that signed the credential, and the principal whose sign-outs end
/// it with the count it was issued under.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CredentialStanding {
    pub key_id: [u8; 32],
    pub signed_out_by: Box<[u8]>,
    pub sign_outs: u64,
}

pub trait HttpAuthenticator: Send + Sync + 'static {
    /// Verify the credential, including any origin policy, at the home's
    /// time. None means missing or invalid credentials.
    fn authenticate(&self, headers: &HeaderMap, now: Timestamp) -> Option<AuthenticatedCaller>;

    /// Whether a caller already verified may still act. This runs on the
    /// reactor before every dispatch and write, so answer from memory. An
    /// idle stream notices an ended session at its next keepalive, within
    /// 30 seconds. Expiry is enforced whatever this returns.
    fn is_session_active(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        caller.expires_at.is_none_or(|at| !at.is_expired_at(now))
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

/// Recheck at dispatch too. A body or upgraded connection can outlive
/// the principal's active standing at HTTP admission.
pub(crate) fn active<P>(
    home: &Home<P>,
    auth: &dyn HttpAuthenticator,
    caller: &AuthenticatedCaller,
) -> Result<PrincipalId, Error> {
    let now = home.clock()?;
    if caller.principal_key.len() > 256
        || caller.expires_at.is_some_and(|at| at.is_expired_at(now))
        || !auth.is_session_active(caller, now)
    {
        return Err(Error::Unauthorized);
    }
    let (id, status) = home.governance().find_principal(&caller.principal_key)?;
    if status != PrincipalStatus::Active {
        return Err(Error::Unauthorized);
    }
    Ok(id)
}
