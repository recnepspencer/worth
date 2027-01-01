#[cfg(feature = "http")]
use http::StatusCode;
#[cfg(feature = "http")]
use serde_json::{json, Value};
use worth_query_host as host;

#[derive(Debug)]
pub enum Error {
    Host(host::Error),
    Invalid,
    InvalidInput {
        action: &'static str,
        field: &'static str,
        reason: InputReason,
    },
    GovernedAction {
        action: &'static str,
        path: &'static str,
    },
    #[cfg(feature = "http")]
    InvalidPage,
    Unauthorized,
    Missing,
    TooLarge,
    Headers,
    Precondition,
    ReviewRequired,
    Contract(String),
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
        match host::Refused::from(e) {
            host::Refused::IdempotencyConflict {} => Self::Conflict,
            host::Refused::InFlight => Self::InFlight,
            host::Refused::Failed(error) if error.is_indeterminate() => Self::Indeterminate,
            host::Refused::Failed(error) => Self::Host(error),
            refusal @ (host::Refused::IdempotencyExpired
            | host::Refused::UnbornQuestionSubject(_)) => Self::Host(refusal.into()),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Host(error) => write!(f, "host refused: {error}"),
            Self::InvalidInput{action,field,reason}=>write!(f,"action `{action}`, field `{field}`: {reason}"),
            Self::GovernedAction{action,path}=>write!(f,"action `{action}` at POST {path} requires quorum. Mount its /plan, /approve and /execute endpoints with ActionRoute::<false, true>::mount."),
            Self::Invalid => f.write_str("invalid HTTP request"),
            #[cfg(feature = "http")]
            Self::InvalidPage => f.write_str("invalid page request"),
            Self::Unauthorized => f.write_str("request is not authenticated"),
            Self::Missing => f.write_str("resource not found"),
            Self::TooLarge => f.write_str("request body exceeds limit"),
            Self::Headers => f.write_str("request headers exceed limit"),
            Self::Contract(detail) => f.write_str(detail),
            Self::ReviewRequired => f.write_str("review requires If-Match"),
            Self::Precondition => f.write_str("request precondition failed"),
            Self::InFlight => f.write_str("keyed request is already in flight"),
            Self::Conflict => f.write_str("keyed request conflicts with a prior request"),
            Self::Offset => f.write_str("upload offset mismatch"),
            Self::Indeterminate => f.write_str("request outcome is indeterminate"),
            Self::Busy => f.write_str("server is busy; retry later"),
            Self::Draining => f.write_str("server is draining"),
            Self::Deadline => f.write_str("request deadline exceeded"),
            Self::Transport => f.write_str("transport failure"),
            Self::Encoding => f.write_str("response encoding failure"),
            Self::Configuration => f.write_str("invalid HTTP server configuration"),
            #[cfg(feature = "http")]
            Self::StepUp(_) => f.write_str("fresh step-up authentication required"),
            #[cfg(feature = "http")]
            Self::UnsupportedCodec {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: unsupported codec ({reason})"),
            #[cfg(feature = "http")]
            Self::UnsupportedShape {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: unsupported shape ({reason})"),
            #[cfg(feature = "http")]
            Self::LossyNumber {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: lossy number ({reason})"),
            #[cfg(feature = "http")]
            Self::NameCollision {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: name collision ({reason})"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Host(error) = self {
            return Some(error);
        }
        None
    }
}

#[cfg(feature = "http")]
impl Error {
    pub(crate) fn problem(&self) -> (StatusCode, Value) {
        use host::RefusalKind::*;
        let mut gate_reason = None;
        let mut domain = None;
        let (status, code, kind, retryable, hint) = match self {
            Self::ReviewRequired => (
                428,
                "PRECONDITION_REQUIRED",
                Stale,
                false,
                "Send the ETag of the reviewed read in If-Match.",
            ),
            Self::InvalidPage => (
                400,
                "INVALID_PAGE",
                Validation,
                false,
                "Use the next cursor from this query and a limit from 1 to 1000.",
            ),
            Self::Host(error) if error.cursor_refusal().is_some() => (
                400,
                "INVALID_PAGE",
                Validation,
                false,
                "Use the next cursor from this query and a limit from 1 to 1000.",
            ),
            Self::Host(_) | Self::Missing | Self::Contract(_) => {
                let (spec, shown) = if let Self::Host(error) = self {
                    error.external_refusal()
                } else {
                    (host::Error::NOT_AVAILABLE, None)
                };
                domain = shown;
                gate_reason = spec.gate_reason.map(|reason| (reason, spec.gate_subject));
                (
                    spec.http_status,
                    spec.code,
                    spec.kind,
                    spec.retryable,
                    spec.fix_hint,
                )
            }
            Self::InvalidInput { reason, .. } => {
                (400, "INVALID_INPUT", Validation, false, reason.hint())
            }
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
            | Self::GovernedAction { .. }
            | Self::Configuration
            | Self::Encoding => (500, "INTERNAL", Internal, false, "Contact the operator."),
        };
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut body = json!({"type":format!("urn:worth:problem:{code}"),"title":code,
            "status":status.as_u16(),"code":code,"kind":format!("{kind:?}"),
            "retryable":retryable,"fix_hint":hint});
        if let Self::InvalidInput {
            action,
            field,
            reason,
        } = self
            && let Some(fields) = body.as_object_mut()
        {
            fields.insert("action".into(), Value::from(*action));
            fields.insert("field".into(), Value::from(*field));
            fields.insert("reason".into(), Value::from(reason.to_string()));
        }
        if let (Some((reason, subject)), Some(fields)) = (gate_reason, body.as_object_mut()) {
            fields.insert("gate_reason".into(), Value::from(reason));
            if let Some(id) = subject {
                fields.insert("gate_subject".into(), Value::from(crate::entity_id::id(id)));
            }
        }
        if let (Some((name, say)), Some(fields)) = (domain, body.as_object_mut()) {
            fields.insert("refusal".into(), Value::from(name));
            fields.insert("say".into(), Value::from(say));
        }
        (status, body)
    }
}

/// Public schema information only. Never includes request text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputReason {
    Object,
    UnknownField,
    Missing(&'static str),
    Expected(&'static str),
}
impl InputReason {
    fn hint(self) -> &'static str {
        match self {
            Self::Object => "Send a JSON object.",
            Self::UnknownField => "Remove fields outside this action's declared input.",
            Self::Missing(shape) | Self::Expected(shape) => shape,
        }
    }
}
impl std::fmt::Display for InputReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(shape) => write!(f, "required field missing. {shape}"),
            Self::Expected(_) | Self::UnknownField | Self::Object => f.write_str(self.hint()),
        }
    }
}
