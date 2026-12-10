//! RFC 9457 problem details: every refusal a caller sees. Each kind has a
//! stable `type` URI, status and title; a detail is curated text, never a
//! refusal's `Display`, a row value or a stack. A row the reader may not
//! see, a withheld field and an absent row are one kind (`not-found`), so
//! no response tells them apart (S8).

use http::StatusCode;
use worth_query_host::Error as HostError;

/// What a refusal is, as the caller may learn it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProblemKind {
    /// A header, path or body is malformed.
    BadRequest,
    /// No credential, or one that does not verify (or has expired).
    Unauthenticated,
    /// The principal may not do this.
    Forbidden,
    /// The action needs a fresh step-up proof.
    StepUpRequired,
    /// Absent, invisible or withheld: never told apart.
    NotFound,
    MethodNotAllowed,
    /// The request conflicts with the state it names (a reused key, a
    /// taken name, an open gesture).
    Conflict,
    /// The branch head moved from the `If-Match` the caller sent.
    PreconditionFailed,
    PayloadTooLarge,
    RangeNotSatisfiable,
    /// A typed value did not decode.
    InvalidInput,
    /// A declared invariant refused the write.
    InvariantRefused,
    /// The domain refused a signed webhook: a terminal receipt answers
    /// every retry of its message the same way.
    WebhookRejected,
    /// The idempotency key predates the retention watermark: whether it
    /// ran once is unknown, so it is not run again.
    IdempotencyUnknown,
    /// Capacity: retry after a while, nothing was accepted.
    RetryLater,
    /// Draining, contended or stopped: retry, nothing was accepted.
    Unavailable,
    /// The program or server is misconfigured.
    Internal,
}

impl ProblemKind {
    /// `(status, slug, title)`.
    const fn spec(self) -> (StatusCode, &'static str, &'static str) {
        match self {
            Self::BadRequest => (
                StatusCode::BAD_REQUEST,
                "bad-request",
                "The request is malformed",
            ),
            Self::Unauthenticated => (
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "Authentication failed",
            ),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden", "Not permitted"),
            Self::StepUpRequired => (
                StatusCode::FORBIDDEN,
                "step-up-required",
                "A fresh step-up proof is required",
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "not-found", "Not found"),
            Self::MethodNotAllowed => (
                StatusCode::METHOD_NOT_ALLOWED,
                "method-not-allowed",
                "Method not allowed",
            ),
            Self::Conflict => (
                StatusCode::CONFLICT,
                "conflict",
                "The request conflicts with current state",
            ),
            Self::PreconditionFailed => (
                StatusCode::PRECONDITION_FAILED,
                "precondition-failed",
                "The branch head moved",
            ),
            Self::PayloadTooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload-too-large",
                "The body exceeds the route's limit",
            ),
            Self::RangeNotSatisfiable => (
                StatusCode::RANGE_NOT_SATISFIABLE,
                "range-not-satisfiable",
                "The range is not satisfiable",
            ),
            Self::InvalidInput => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid-input",
                "A value did not decode",
            ),
            Self::InvariantRefused => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "invariant-refused",
                "An invariant refused the write",
            ),
            Self::WebhookRejected => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "webhook-rejected",
                "The webhook was rejected",
            ),
            Self::IdempotencyUnknown => (
                StatusCode::CONFLICT,
                "idempotency-unknown",
                "Whether this key ran is unknown",
            ),
            Self::RetryLater => (StatusCode::TOO_MANY_REQUESTS, "retry-later", "Retry later"),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "Service unavailable; retry",
            ),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Internal error",
            ),
        }
    }
}

/// One RFC 9457 problem: `application/problem+json`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProblemDetails {
    kind: ProblemKind,
    detail: Option<Box<str>>,
}

impl ProblemDetails {
    pub const fn new(kind: ProblemKind) -> Self {
        Self { kind, detail: None }
    }

    /// The same problem with curated `detail`; never pass a refusal's
    /// `Display` or a row value.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<Box<str>>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn kind(&self) -> ProblemKind {
        self.kind
    }

    pub fn status(&self) -> StatusCode {
        self.kind.spec().0
    }

    /// The stable `type` URI, `urn:worth:problem:<slug>`.
    pub fn type_uri(&self) -> String {
        format!("urn:worth:problem:{}", self.kind.spec().1)
    }

    pub fn title(&self) -> &'static str {
        self.kind.spec().2
    }

    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Whether a retry may succeed: nothing was accepted.
    pub fn retryable(&self) -> bool {
        matches!(
            self.kind,
            ProblemKind::RetryLater | ProblemKind::Unavailable
        )
    }

    /// The JSON body.
    pub fn to_json(&self) -> String {
        let mut json = format!(
            "{{\"type\":{},\"title\":{},\"status\":{}",
            quoted(&self.type_uri()),
            quoted(self.title()),
            self.status().as_u16()
        );
        if let Some(detail) = &self.detail {
            json.push_str(",\"detail\":");
            json.push_str(&quoted(detail));
        }
        json.push('}');
        json
    }

    /// The problem a front-door refusal answers the caller with. Every
    /// variant is named, so a new refusal is a compile error here.
    pub fn from_host(error: &HostError) -> Self {
        use ProblemKind as K;
        match error {
            HostError::NotFound(_) | HostError::Withheld { .. } => Self::new(K::NotFound),
            HostError::UnknownCommit(_) | HostError::UnknownBookmark => Self::new(K::NotFound),
            HostError::BranchName { exists: false } => Self::new(K::NotFound),
            HostError::BranchName { exists: true } => {
                Self::new(K::Conflict).with_detail("the branch name is taken")
            }
            HostError::Authz(_) => Self::new(K::Forbidden),
            HostError::StepUpRequired(_) => Self::new(K::StepUpRequired),
            HostError::Invariant { rule, .. } => Self::new(K::InvariantRefused).with_detail(*rule),
            HostError::Declaration(_) => Self::new(K::InvalidInput),
            HostError::Cursor(_) => Self::new(K::BadRequest)
                .with_detail("the pagination cursor was refused; restart from the first page"),
            HostError::GestureOpen(_) => {
                Self::new(K::Conflict).with_detail("the branch is an open gesture")
            }
            HostError::SpeculativeEffect { .. } => Self::new(K::Conflict)
                .with_detail("an external effect may not run on a speculative branch"),
            HostError::Contended { .. } => Self::new(K::RetryLater),
            HostError::HomeClosed | HostError::HoldersRemain(_) => Self::new(K::Unavailable),
            HostError::Exec(_) | HostError::Relational(_) | HostError::Store(_) => {
                Self::new(K::Unavailable)
            }
            HostError::Unsupported { .. } | HostError::Undeclared { .. } => Self::new(K::Internal),
            HostError::UndeclaredWrite { .. } | HostError::Poisoned => Self::new(K::Internal),
        }
    }
}

impl From<ProblemKind> for ProblemDetails {
    fn from(kind: ProblemKind) -> Self {
        Self::new(kind)
    }
}

/// `text` as a JSON string literal.
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
