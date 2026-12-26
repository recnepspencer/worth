#[cfg(feature = "http")]
use http::StatusCode;
#[cfg(feature = "http")]
use serde_json::{json, Value};
use worth_query_host as host;

#[derive(Debug)]
pub enum Error {
    Host(host::Error),
    Invalid,
    #[cfg(feature = "http")]
    InvalidPage,
    Unauthorized,
    Missing,
    TooLarge,
    Headers,
    Precondition,
    InFlight,
    Conflict,
    Offset,
    Indeterminate,
    Busy,
    Draining,
    Deadline,
    Transport,
    Encoding,
    Configuration,
    /// The request needs a fresh step-up for this challenge.
    #[cfg(feature = "http")]
    StepUp(Box<crate::StepUpChallenge>),
    #[cfg(feature = "http")]
    UnsupportedCodec {
        method: &'static str,
        path: &'static str,
        reason: &'static str,
    },
    #[cfg(feature = "http")]
    UnsupportedShape {
        method: &'static str,
        path: &'static str,
        reason: &'static str,
    },
    #[cfg(feature = "http")]
    LossyNumber {
        method: &'static str,
        path: &'static str,
        reason: &'static str,
    },
    #[cfg(feature = "http")]
    NameCollision {
        method: &'static str,
        path: &'static str,
        reason: String,
    },
}

impl From<host::Error> for Error {
    fn from(e: host::Error) -> Self {
        Self::Host(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

#[cfg(feature = "http")]
impl Error {
    pub(crate) fn problem(&self) -> (StatusCode, Value) {
        use host::RefusalKind::*;
        let mut gate_reason = None;
        let (status, code, kind, retryable, hint) = match self {
            Self::Host(host::Error::ReleaseUnavailable) => {
                return (
                    StatusCode::FORBIDDEN,
                    json!({"code":"RELEASE_UNAVAILABLE","status":403}),
                );
            }
            Self::InvalidPage | Self::Host(host::Error::Cursor(_)) => (
                400,
                "INVALID_PAGE",
                Validation,
                false,
                "Use the next cursor from this query and a limit from 1 to 1000.",
            ),
            Self::Host(error) => {
                let spec = error.spec();
                if !spec.s8_oracle_safe {
                    return Self::Missing.problem();
                }
                gate_reason = spec.gate_reason.map(|reason| (reason, spec.gate_subject));
                (
                    spec.http_status,
                    spec.code,
                    spec.kind,
                    spec.retryable,
                    spec.fix_hint,
                )
            }
            Self::Missing => (
                404,
                "NOT_FOUND",
                NotFound,
                false,
                "Check the resource and its visibility.",
            ),
            Self::Invalid => (
                400,
                "INVALID_REQUEST",
                Validation,
                false,
                "Check the request fields and headers.",
            ),
            Self::Unauthorized => (
                401,
                "UNAUTHENTICATED",
                Authz,
                false,
                "Supply valid credentials.",
            ),
            Self::StepUp(_) => (
                401,
                "STEP_UP_REQUIRED",
                Authz,
                false,
                "Authenticate afresh for the challenge in WWW-Authenticate.",
            ),
            Self::TooLarge => (
                413,
                "BODY_LIMIT",
                Validation,
                false,
                "Reduce the request size.",
            ),
            Self::Headers => (
                431,
                "HEADER_LIMIT",
                Validation,
                false,
                "Reduce the header size.",
            ),
            Self::Precondition => (
                412,
                "PRECONDITION_FAILED",
                Stale,
                false,
                "Read the resource again.",
            ),
            Self::InFlight => (
                409,
                "IN_FLIGHT",
                Conflict,
                true,
                "Retry the same keyed request later.",
            ),
            Self::Offset => (
                409,
                "UPLOAD_OFFSET",
                Conflict,
                true,
                "Query the durable upload offset.",
            ),
            Self::Conflict => (
                409,
                "KEY_CONFLICT",
                Conflict,
                false,
                "Use a new key for a different request.",
            ),
            Self::Indeterminate => (
                503,
                "INDETERMINATE",
                Unavailable,
                false,
                "Reconcile the outcome after recovery.",
            ),
            Self::Busy | Self::Draining => (503, "UNAVAILABLE", Unavailable, true, "Retry later."),
            Self::Deadline => (408, "TIMEOUT", Unavailable, true, "Check the connection."),
            Self::UnsupportedCodec { .. }
            | Self::UnsupportedShape { .. }
            | Self::LossyNumber { .. }
            | Self::NameCollision { .. }
            | Self::Transport
            | Self::Configuration
            | Self::Encoding => (500, "INTERNAL", Internal, false, "Contact the operator."),
        };
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut body = json!({"type":format!("urn:worth:problem:{code}"),"title":code,
            "status":status.as_u16(),"code":code,"kind":format!("{kind:?}"),
            "retryable":retryable,"fix_hint":hint});
        if let (Some((reason, subject)), Some(fields)) = (gate_reason, body.as_object_mut()) {
            fields.insert("gate_reason".into(), Value::from(reason));
            if let Some(id) = subject {
                fields.insert("gate_subject".into(), Value::from(crate::entity_id::id(id)));
            }
        }
        (status, body)
    }
}
