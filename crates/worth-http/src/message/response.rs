//! What a route handler answers with, and the problem response every
//! refusal becomes.

use bytes::Bytes;
use http::header::{CONTENT_TYPE, RETRY_AFTER};
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};

use super::body::ResponseBody;
use crate::problem::ProblemDetails;

/// One buffered response.
#[derive(Debug)]
pub struct HttpResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl HttpResponse {
    /// An empty response with `status`.
    pub fn new(status: StatusCode) -> Self {
        Self {
            status,
            headers: HeaderMap::new(),
            body: Bytes::new(),
        }
    }

    /// `200 OK` carrying `body` as `content_type`.
    pub fn ok(content_type: &'static str, body: impl Into<Bytes>) -> Self {
        Self::new(StatusCode::OK)
            .with_header(CONTENT_TYPE, HeaderValue::from_static(content_type))
            .with_body(body)
    }

    /// `200 OK` carrying `json` as `application/json`.
    pub fn json(json: impl Into<String>) -> Self {
        Self::ok("application/json", json.into())
    }

    pub fn no_content() -> Self {
        Self::new(StatusCode::NO_CONTENT)
    }

    /// The problem `problem` as `application/problem+json`; a retryable
    /// one carries `Retry-After: 1`.
    pub fn problem(problem: &ProblemDetails) -> Self {
        let response = Self::new(problem.status())
            .with_header(
                CONTENT_TYPE,
                HeaderValue::from_static("application/problem+json"),
            )
            .with_body(problem.to_json());
        match problem.retryable() {
            true => response.with_header(RETRY_AFTER, HeaderValue::from_static("1")),
            false => response,
        }
    }

    #[must_use]
    pub fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }

    #[must_use]
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.insert(name, value);
        self
    }

    #[must_use]
    pub fn with_body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = body.into();
        self
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    pub(crate) fn into_http(self) -> http::Response<ResponseBody> {
        streamed(
            self.status,
            self.headers,
            ResponseBody::Full(Some(self.body)),
        )
    }
}

impl From<ProblemDetails> for HttpResponse {
    fn from(problem: ProblemDetails) -> Self {
        Self::problem(&problem)
    }
}

/// A response of `status` and `headers` over `body`.
pub(crate) fn streamed(
    status: StatusCode,
    headers: HeaderMap,
    body: ResponseBody,
) -> http::Response<ResponseBody> {
    let mut response = http::Response::new(body);
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}
