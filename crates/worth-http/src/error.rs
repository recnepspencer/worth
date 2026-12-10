//! The one refusal type of the HTTP edge: what failed while configuring,
//! binding, admitting or shutting down, and how to fix it. Per-request
//! refusals never surface here; they answer the caller as a
//! [`ProblemDetails`](crate::ProblemDetails).

use std::fmt;

/// Why configuring, binding, admitting or shutting down the server failed.
#[derive(Debug)]
pub enum Error {
    /// The listener could not bind or accept.
    Io(std::io::Error),
    /// The TLS material or client-certificate roots were refused.
    Tls(Box<dyn std::error::Error + Send + Sync>),
    /// A route pattern is malformed or already registered.
    Route { pattern: String, why: &'static str },
    /// A configuration value is out of range or inconsistent.
    Config { why: &'static str },
    /// A SPIFFE id is not `spiffe://<trust-domain>/<path>`.
    Spiffe { id: String },
    /// The admission gate is draining or closed: it admits nothing new.
    Draining,
    /// The home refused while the server drained it.
    Host(worth_query_host::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "listener I/O failed: {error}"),
            Self::Tls(error) => write!(f, "TLS configuration refused: {error}; supply a PEM chain, its PKCS#8 key and, for mTLS, the client CA"),
            Self::Route { pattern, why } => write!(f, "route `{pattern}` refused: {why}"),
            Self::Config { why } => write!(f, "server configuration refused: {why}"),
            Self::Spiffe { id } => write!(f, "`{id}` is not a SPIFFE id; write spiffe://<trust-domain>/<path>"),
            Self::Draining => f.write_str("the admission gate is draining; it admits no new request, stream or upload"),
            Self::Host(error) => write!(f, "the home refused: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Tls(error) => Some(error.as_ref()),
            Self::Host(error) => Some(error),
            Self::Route { .. } | Self::Config { .. } | Self::Spiffe { .. } | Self::Draining => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rustls::Error> for Error {
    fn from(error: rustls::Error) -> Self {
        Self::Tls(Box::new(error))
    }
}

impl From<worth_query_host::Error> for Error {
    fn from(error: worth_query_host::Error) -> Self {
        Self::Host(error)
    }
}
