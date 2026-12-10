//! The server's configuration: its TLS identity (or plaintext HTTP/2 on
//! loopback only), how requests authenticate, which branches they may
//! name, and how large a body each route reads.

use std::net::SocketAddr;

use crate::auth::Authenticator;
use crate::branch::BranchHeaderPolicy;
use crate::error::Error;
use crate::tls::TlsConfig;

const DEFAULT_MAX_BODY: usize = 1 << 20;
const DEFAULT_MAX_CHUNK: usize = 8 << 20;

/// How the server listens and authenticates.
#[derive(Clone)]
pub struct HttpServerConfig {
    pub(crate) tls: Option<TlsConfig>,
    pub(crate) auth: Authenticator,
    pub(crate) branches: BranchHeaderPolicy,
    pub(crate) max_body: usize,
    pub(crate) max_chunk: usize,
}

impl HttpServerConfig {
    /// HTTP/2 over TLS 1.3, authenticating requests with `auth`.
    pub fn tls(tls: TlsConfig, auth: Authenticator) -> Self {
        Self::with(Some(tls), auth)
    }

    /// HTTP/2 without TLS (prior knowledge), for a loopback listener
    /// behind a local proxy or in a test; binding any other address is
    /// refused.
    pub fn plaintext_loopback(auth: Authenticator) -> Self {
        Self::with(None, auth)
    }

    fn with(tls: Option<TlsConfig>, auth: Authenticator) -> Self {
        Self {
            tls,
            auth,
            branches: BranchHeaderPolicy::main_only(),
            max_body: DEFAULT_MAX_BODY,
            max_chunk: DEFAULT_MAX_CHUNK,
        }
    }

    /// The branches requests may name; the main branch only by default.
    #[must_use]
    pub fn branches(mut self, policy: BranchHeaderPolicy) -> Self {
        self.branches = policy;
        self
    }

    /// The largest action, query or stream request body read, 1 MiB by
    /// default.
    #[must_use]
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    /// The largest body one upload request appends, 8 MiB by default.
    #[must_use]
    pub fn max_upload_chunk(mut self, bytes: usize) -> Self {
        self.max_chunk = bytes;
        self
    }

    /// Refuses a plaintext listener on a non-loopback address.
    pub(crate) fn check_bind(&self, address: SocketAddr) -> Result<(), Error> {
        match self.tls.is_some() || address.ip().is_loopback() {
            true => Ok(()),
            false => Err(Error::Config {
                why: "plaintext HTTP/2 binds loopback only; configure TLS 1.3",
            }),
        }
    }
}
