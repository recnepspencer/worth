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
        Error::Host(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Host(error) => write!(f, "host refused: {error}"),
            Error::Invalid => f.write_str("invalid HTTP request"),
            #[cfg(feature = "http")]
            Error::InvalidPage => f.write_str("invalid page request"),
            Error::Unauthorized => f.write_str("request is not authenticated"),
            Error::Missing => f.write_str("resource not found"),
            Error::TooLarge => f.write_str("request body exceeds limit"),
            Error::Headers => f.write_str("request headers exceed limit"),
            Error::Contract(detail) => f.write_str(detail),
            Error::ReviewRequired => f.write_str("review requires If-Match"),
            Error::Precondition => f.write_str("request precondition failed"),
            Error::InFlight => f.write_str("keyed request is already in flight"),
            Error::Conflict => f.write_str("keyed request conflicts with a prior request"),
            Error::Offset => f.write_str("upload offset mismatch"),
            Error::Indeterminate => f.write_str("request outcome is indeterminate"),
            Error::Busy => f.write_str("server is busy; retry later"),
            Error::Draining => f.write_str("server is draining"),
            Error::Deadline => f.write_str("request deadline exceeded"),
            Error::Transport => f.write_str("transport failure"),
            Error::Encoding => f.write_str("response encoding failure"),
            Error::Configuration => f.write_str("invalid HTTP server configuration"),
            #[cfg(feature = "http")]
            Error::StepUp(_) => f.write_str("fresh step-up authentication required"),
            #[cfg(feature = "http")]
            Error::UnsupportedCodec {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: unsupported codec ({reason})"),
            #[cfg(feature = "http")]
            Error::UnsupportedShape {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: unsupported shape ({reason})"),
            #[cfg(feature = "http")]
            Error::LossyNumber {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: lossy number ({reason})"),
            #[cfg(feature = "http")]
            Error::NameCollision {
                method,
                path,
                reason,
            } => write!(f, "{method} {path}: name collision ({reason})"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Error::Host(error) = self {
            return Some(error);
        }
        None
    }
}

#[cfg(feature = "http")]
pub(crate) type Reader = fn(&host::Error) -> Option<String>;

#[cfg(feature = "http")]
pub(crate) fn declared<P: worth_query_decl::WorthProgram>(error: &host::Error) -> Option<String> {
    struct Evidence<'a>(&'a host::Error);
    impl worth_query_decl::__macro::RefusalReader for Evidence<'_> {
        fn read<W: worth_query_decl::lowering::WorthProducer>(&self) -> Option<String> {
            self.0
                .producer_refusal::<W>()
                .map(|reason| reason.to_string())
        }
    }
    P::read_refusal(&Evidence(error))
}

/// The host releases typed evidence only to the transaction reader.
/// Never render an arbitrary host diagnostic, subject, or stored payload.
#[cfg(feature = "http")]
pub(crate) fn collapse_for_wire(err: &Error, reader: Option<Reader>) -> (StatusCode, Value) {
    use host::RefusalKind::*;
    let mut gate_reason = None;
    let mut declared = None;
    let (status, code, kind, retryable, hint) = match err {
        Error::ReviewRequired => (
            428,
            "PRECONDITION_REQUIRED",
            Stale,
            false,
            "Send the ETag of the reviewed read in If-Match.",
        ),
        Error::InvalidPage => (
            400,
            "INVALID_PAGE",
            Validation,
            false,
            "Use the next cursor from this query and a limit from 1 to 1000.",
        ),
        Error::Host(error) if error.cursor_refusal().is_some() => (
            400,
            "INVALID_PAGE",
            Validation,
            false,
            "Use the next cursor from this query and a limit from 1 to 1000.",
        ),
        Error::Host(error)
            if let Some((producer, _)) = error.producer_refusal_meta()
                && let Some(say) = reader.and_then(|read| read(error)) =>
        {
            declared = Some((producer, say));
            let spec = error.spec();
            (
                spec.http_status,
                spec.code,
                spec.kind,
                spec.retryable,
                spec.fix_hint,
            )
        }
        Error::Host(error)
            if reader.is_some()
                && error.spec().s8_oracle_safe
                && (matches!(error.kind(), Gate | Stale)
                    || matches!(error.code(), "REL_UPLOAD_FINISHED" | "STORE_LEASE_BUSY")) =>
        {
            let spec = error.spec();
            gate_reason = spec.gate_reason.map(|reason| (reason, spec.gate_subject));
            (
                spec.http_status,
                spec.code,
                spec.kind,
                spec.retryable,
                spec.fix_hint,
            )
        }
        Error::Missing | Error::Host(_) | Error::Contract(_) => (
            404,
            "NOT_AVAILABLE",
            NotFound,
            false,
            "Check the resource and its visibility.",
        ),
        Error::Invalid => (
            400,
            "INVALID_REQUEST",
            Validation,
            false,
            "Check the request fields and headers.",
        ),
        Error::Unauthorized => (
            401,
            "UNAUTHENTICATED",
            Authz,
            false,
            "Supply valid credentials.",
        ),
        Error::StepUp(_) => (
            401,
            "STEP_UP_REQUIRED",
            Authz,
            false,
            "Authenticate afresh for the challenge in WWW-Authenticate.",
        ),
        Error::TooLarge => (
            413,
            "BODY_LIMIT",
            Validation,
            false,
            "Reduce the request size.",
        ),
        Error::Headers => (
            431,
            "HEADER_LIMIT",
            Validation,
            false,
            "Reduce the header size.",
        ),
        Error::Precondition => (
            412,
            "PRECONDITION_FAILED",
            Stale,
            false,
            "Read the resource again.",
        ),
        Error::InFlight => (
            409,
            "IN_FLIGHT",
            Conflict,
            true,
            "Retry the same keyed request later.",
        ),
        Error::Offset => (
            409,
            "UPLOAD_OFFSET",
            Conflict,
            true,
            "Query the durable upload offset.",
        ),
        Error::Conflict => (
            409,
            "KEY_CONFLICT",
            Conflict,
            false,
            "Use a new key for a different request.",
        ),
        Error::Indeterminate => (
            503,
            "INDETERMINATE",
            Unavailable,
            false,
            "Reconcile the outcome after recovery.",
        ),
        Error::Busy | Error::Draining => (503, "UNAVAILABLE", Unavailable, true, "Retry later."),
        Error::Deadline => (408, "TIMEOUT", Unavailable, true, "Check the connection."),
        Error::UnsupportedCodec { .. }
        | Error::UnsupportedShape { .. }
        | Error::LossyNumber { .. }
        | Error::NameCollision { .. }
        | Error::Encoding
        | Error::Transport
        | Error::Configuration => (500, "INTERNAL", Internal, false, "Contact the operator."),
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
    if let (Some((producer, say)), Some(fields)) = (declared, body.as_object_mut()) {
        fields.insert("refusal".into(), Value::from(producer));
        fields.insert("say".into(), Value::from(say));
    }
    (status, body)
}
