use bytes::Bytes;
use http::{header, Response, StatusCode};
use http_body_util::Full;
use serde::Serialize;
use worth_query_host::facade::{
    DenialClass, DiagnosticDetail, Disposition, Reportable, WorthQueryRefusalCategory,
    WorthQueryRefusalSummary,
};

pub type HttpResponse = Response<Full<Bytes>>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HttpDisclosurePosture {
    #[default]
    HideExistence,
    RevealDenials,
}

/// An RFC 9457 problem with a static, audience-safe title.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProblemDetails {
    #[serde(rename = "type")]
    kind: &'static str,
    title: &'static str,
    status: u16,
    #[serde(skip)]
    retry: bool,
}

pub trait IntoHttpProblem {
    fn into_http_problem(self) -> ProblemDetails;
}

impl IntoHttpProblem for std::convert::Infallible {
    fn into_http_problem(self) -> ProblemDetails {
        match self {}
    }
}

impl IntoHttpProblem for worth_query_host::facade::WorthQueryDomainRefusal {
    fn into_http_problem(self) -> ProblemDetails {
        ProblemDetails::domain_denied()
    }
}

impl IntoHttpProblem for worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial {
    fn into_http_problem(self) -> ProblemDetails {
        ProblemDetails::domain_denied()
    }
}

impl ProblemDetails {
    fn new(status: u16, kind: &'static str, title: &'static str) -> Self {
        Self {
            kind,
            title,
            status,
            retry: false,
        }
    }

    /// Declare a stable application-owned problem URI and public title.
    pub fn domain(kind: &'static str, title: &'static str) -> Self {
        Self::new(422, kind, title)
    }

    pub fn domain_denied() -> Self {
        Self::domain(
            "urn:worth:http:domain-denied",
            "The application denied this request",
        )
    }

    pub fn status(&self) -> StatusCode {
        StatusCode::from_u16(self.status).expect("valid problem status")
    }

    pub fn bad_request() -> Self {
        Self::new(400, "urn:worth:http:bad-request", "Invalid request")
    }

    pub(crate) fn unauthenticated() -> Self {
        Self::new(
            401,
            "urn:worth:http:authentication-required",
            "Authentication required",
        )
    }

    pub(crate) fn websocket_version() -> Self {
        Self::new(
            426,
            "urn:worth:http:websocket-version",
            "WebSocket version 13 is required",
        )
    }

    pub(crate) fn authentication_unavailable() -> Self {
        Self::new(
            503,
            "urn:worth:http:authentication-unavailable",
            "Authentication unavailable",
        )
    }

    pub(crate) fn kms_unavailable() -> Self {
        Self::new(
            503,
            "urn:worth:http:kms-unavailable",
            "Credential key service unavailable",
        )
    }

    pub(crate) fn missing() -> Self {
        Self::new(404, "urn:worth:http:not-found", "Not found")
    }

    pub(crate) fn conflict() -> Self {
        Self::new(409, "urn:worth:http:commit-conflict", "Commit conflict")
    }

    pub(crate) fn intent_drift() -> Self {
        Self::new(
            409,
            "urn:worth:http:idempotency-intent-drift",
            "Idempotency key already used with a different intent",
        )
    }

    pub(crate) fn head_moved() -> Self {
        Self::new(
            412,
            "urn:worth:http:expected-head-moved",
            "Expected head moved",
        )
    }

    pub(crate) fn too_large() -> Self {
        Self::new(
            413,
            "urn:worth:http:body-too-large",
            "Request body too large",
        )
    }

    pub(crate) fn overloaded() -> Self {
        Self::new(
            429,
            "urn:worth:http:admission-overloaded",
            "Request capacity reached",
        )
        .retryable(true)
    }

    pub(crate) fn headers_too_large() -> Self {
        Self::new(
            431,
            "urn:worth:http:headers-too-large",
            "Request headers too large",
        )
    }

    pub(crate) fn cancelled() -> Self {
        Self::new(499, "urn:worth:http:cancelled", "Request cancelled")
    }

    pub(crate) fn internal() -> Self {
        Self::new(500, "urn:worth:http:internal", "Internal server error")
    }

    pub(crate) fn draining() -> Self {
        Self::new(503, "urn:worth:http:draining", "Server draining").retryable(true)
    }

    pub(crate) fn timeout() -> Self {
        Self::new(
            504,
            "urn:worth:http:deadline-exceeded",
            "Request deadline exceeded",
        )
    }

    pub(crate) fn from_summary(
        summary: WorthQueryRefusalSummary,
        disclosure: HttpDisclosurePosture,
    ) -> Self {
        use WorthQueryRefusalCategory as Category;
        let retryable = summary.retryable();
        match (summary.category(), summary.operator_report()) {
            (Category::NotFound, _) => Self::missing(),
            (Category::PermissionDenied, _) => Self::forbidden(disclosure),
            (Category::SessionExpired, _) => Self::expired(disclosure),
            (Category::Storage, _) => Self::storage_unavailable().retryable(retryable),
            (_, Some(report)) => Self::from_class(report.denial_class(), retryable, disclosure),
            (Category::Validation, None) => Self::domain_denied(),
            (Category::Conflict, None) => Self::conflict(),
            (Category::Unsupported, None) => Self::bad_request(),
            (Category::Capacity, None) => Self::work_exhausted(),
            (Category::Interrupted, None) => Self::cancelled(),
            (Category::Unavailable, None) => Self::unavailable(),
            (Category::Internal, None) => Self::internal(),
        }
    }

    pub(crate) fn from_report(denial: &dyn Reportable, disclosure: HttpDisclosurePosture) -> Self {
        let report = denial.to_operator_report(DiagnosticDetail::Redacted);
        Self::from_class(
            report.denial_class(),
            matches!(report.disposition(), Disposition::Retry(_)),
            disclosure,
        )
    }

    fn from_class(class: DenialClass, retryable: bool, disclosure: HttpDisclosurePosture) -> Self {
        let problem = match class {
            DenialClass::Authorization => Self::forbidden(disclosure),
            DenialClass::Cancelled => Self::cancelled(),
            DenialClass::DeadlineElapsed => Self::timeout(),
            DenialClass::Conflict => Self::conflict(),
            DenialClass::Exhausted => Self::work_exhausted(),
            DenialClass::ExternalEffect | DenialClass::Unavailable => Self::unavailable(),
            DenialClass::InvalidInput => Self::bad_request(),
            DenialClass::Invariant | DenialClass::RelationLaw => Self::domain_denied(),
            DenialClass::NotFound => Self::missing(),
            _ => Self::internal(),
        };
        let retryable = retryable && problem.status == 503;
        problem.retryable(retryable)
    }

    pub(super) fn forbidden(disclosure: HttpDisclosurePosture) -> Self {
        match disclosure {
            HttpDisclosurePosture::HideExistence => Self::missing(),
            HttpDisclosurePosture::RevealDenials => {
                Self::new(403, "urn:worth:http:forbidden", "Forbidden")
            }
        }
    }

    fn expired(disclosure: HttpDisclosurePosture) -> Self {
        match disclosure {
            HttpDisclosurePosture::HideExistence => Self::missing(),
            HttpDisclosurePosture::RevealDenials => Self::unauthenticated(),
        }
    }

    pub(super) fn unavailable() -> Self {
        Self::new(503, "urn:worth:http:unavailable", "Service unavailable")
    }

    pub(super) fn storage_unavailable() -> Self {
        Self::new(
            503,
            "urn:worth:http:storage-unavailable",
            "Storage unavailable",
        )
    }

    pub(super) fn work_exhausted() -> Self {
        Self::new(
            503,
            "urn:worth:http:work-exhausted",
            "Work budget exhausted",
        )
    }

    fn retryable(mut self, retryable: bool) -> Self {
        self.retry = retryable;
        self
    }

    pub fn into_response(self) -> HttpResponse {
        let body = serde_json::to_vec(&self).expect("static problem serializes");
        let mut response = response(self.status(), "application/problem+json", body);
        if self.retry {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, "1".parse().unwrap());
        }
        if self.status == 401 {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, "Bearer".parse().unwrap());
        }
        if self.status == 426 {
            response
                .headers_mut()
                .insert(header::SEC_WEBSOCKET_VERSION, "13".parse().unwrap());
        }
        response
    }
}

pub(crate) fn json(status: StatusCode, body: &impl Serialize) -> HttpResponse {
    match serde_json::to_vec(body) {
        Ok(body) => response(status, "application/json", body),
        Err(_) => ProblemDetails::internal().into_response(),
    }
}

fn response(status: StatusCode, content_type: &'static str, body: Vec<u8>) -> HttpResponse {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, body.len())
        .header(header::CACHE_CONTROL, "no-store")
        .body(Full::new(Bytes::from(body)))
        .expect("valid HTTP response")
}
