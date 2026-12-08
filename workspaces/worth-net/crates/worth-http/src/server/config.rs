use std::{net::SocketAddr, sync::Arc, time::Duration};

use crate::{
    auth::HttpAuthentication,
    protocol::{BranchHeaderPolicy, HttpDisclosurePosture},
    router::WorthHttpRouter,
};
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{Home, InstallableProgram};

use super::{HttpServerError, MtlsServerConfig, WorthHttpServer};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HttpLimits {
    pub max_connections: usize,
    pub max_requests: usize,
    pub max_header_bytes: usize,
    pub max_json_body_bytes: usize,
    pub header_timeout: Duration,
    pub request_timeout: Duration,
}

impl Default for HttpLimits {
    fn default() -> Self {
        Self {
            max_connections: 128,
            max_requests: 32,
            max_header_bytes: 16 * 1024,
            max_json_body_bytes: 1024 * 1024,
            header_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(30),
        }
    }
}

impl HttpLimits {
    pub(super) fn validate(self) -> Result<Self, HttpServerError> {
        if self.max_connections == 0
            || self.max_connections > tokio::sync::Semaphore::MAX_PERMITS
            || self.max_requests == 0
            || self.max_requests > tokio::sync::Semaphore::MAX_PERMITS
            || self.max_header_bytes == 0
            || u32::try_from(self.max_header_bytes).is_err()
            || self.max_json_body_bytes == 0
            || self.header_timeout.is_zero()
            || self.request_timeout.is_zero()
            || self.header_timeout > Duration::from_secs(3600)
            || self.request_timeout > Duration::from_secs(3600)
        {
            return Err(HttpServerError::InvalidLimits);
        }
        Ok(self)
    }
}

#[derive(Default, Clone)]
pub enum HttpTlsPolicy {
    #[default]
    PlaintextLoopback,
    Tls13(Arc<rustls::ServerConfig>),
    /// TLS 1.3, a verified client certificate, and HTTP/2 are required.
    MutualTls13H2(MtlsServerConfig),
    PlaintextNonLoopbackUnsafe,
}

impl HttpTlsPolicy {
    pub(super) fn tls_config(&self) -> Option<&Arc<rustls::ServerConfig>> {
        match self {
            Self::Tls13(config) => Some(config),
            Self::MutualTls13H2(config) => Some(config.rustls_config()),
            Self::PlaintextLoopback | Self::PlaintextNonLoopbackUnsafe => None,
        }
    }

    pub(super) fn check_address(&self, address: SocketAddr) -> Result<(), HttpServerError> {
        match self {
            Self::PlaintextLoopback if !address.ip().is_loopback() => {
                Err(HttpServerError::PlaintextNonLoopbackRefused)
            }
            _ => Ok(()),
        }
    }
}

pub struct WorthHttpServerBuilder<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    pub(super) owner: ServerOwner<P>,
    pub(super) router: WorthHttpRouter<S, P>,
    pub(super) limits: HttpLimits,
    pub(super) auth: Option<HttpAuthentication<S>>,
    pub(super) tls: HttpTlsPolicy,
    pub(super) disclosure: HttpDisclosurePosture,
    pub(super) branches: BranchHeaderPolicy,
}

pub(super) enum ServerOwner<P: InstallableProgram> {
    Owned(Home<P>),
    Shared(Arc<Home<P>>),
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpServerBuilder<S, P> {
    pub(super) fn new(owner: ServerOwner<P>, router: WorthHttpRouter<S, P>) -> Self {
        Self {
            owner,
            router,
            limits: HttpLimits::default(),
            auth: None,
            tls: HttpTlsPolicy::default(),
            disclosure: HttpDisclosurePosture::default(),
            branches: BranchHeaderPolicy::default(),
        }
    }

    pub fn with_limits(mut self, limits: HttpLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn with_authentication(mut self, authentication: HttpAuthentication<S>) -> Self {
        self.auth = Some(authentication);
        self
    }

    pub fn with_tls(mut self, tls: HttpTlsPolicy) -> Self {
        self.tls = tls;
        self
    }

    pub fn with_disclosure(mut self, disclosure: HttpDisclosurePosture) -> Self {
        self.disclosure = disclosure;
        self
    }

    pub fn with_branch_headers(mut self, branches: BranchHeaderPolicy) -> Self {
        self.branches = branches;
        self
    }

    pub fn build(self) -> Result<WorthHttpServer<S, P>, HttpServerError> {
        WorthHttpServer::from_builder(self)
    }
}
