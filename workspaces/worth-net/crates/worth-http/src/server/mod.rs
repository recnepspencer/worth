mod admission;
mod config;
mod connection;
mod lifecycle;
mod listener;
mod media;
mod mtls;
mod payload;
mod request;
mod request_authentication;
mod streaming;
mod wire;

use std::sync::{atomic::AtomicU64, Arc, Mutex};

use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{Home, InstallableProgram};

use crate::{
    auth::AdmittedHttpAuthentication,
    protocol::{BranchHeaderPolicy, HttpDisclosurePosture},
    realtime::LiveWorker,
    router::WorthHttpRouter,
};
use admission::{AdmissionRefused, HttpAdmissionGate};
pub(crate) use admission::{ConnectionLease, Phase, RequestLease};
use config::ServerOwner;
pub(crate) use wire::WireResponse;

pub use config::{HttpLimits, HttpTlsPolicy, WorthHttpServerBuilder};
pub use lifecycle::{HttpDrainError, HttpDrainReport, HttpServerHandle};
pub use listener::HttpListener;
pub use mtls::{MtlsServerConfig, MtlsServerConfigError};
pub use streaming::{HttpWorkLease, HttpWorkerAdmissionError};

#[derive(Debug)]
pub enum HttpServerError {
    InvalidLimits,
    AuthenticationConfiguration,
    PlaintextNonLoopbackRefused,
    AdmissionOverloaded,
    Draining,
    Io(std::io::Error),
    TlsHandshake,
    TlsVersionRefused,
    MutualTlsRequired,
    Connection,
    ListenerTask,
}

impl std::fmt::Display for HttpServerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for HttpServerError {}

impl From<AdmissionRefused> for HttpServerError {
    fn from(refusal: AdmissionRefused) -> Self {
        match refusal {
            AdmissionRefused::Overloaded => Self::AdmissionOverloaded,
            AdmissionRefused::Draining => Self::Draining,
        }
    }
}

pub struct WorthHttpServer<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    inner: Arc<Server<S, P>>,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> Clone for WorthHttpServer<S, P> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

struct Server<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    home: Mutex<lifecycle::HomeCustody<P>>,
    router: WorthHttpRouter<S, P>,
    limits: HttpLimits,
    gate: Arc<HttpAdmissionGate>,
    auth: Option<AdmittedHttpAuthentication<S>>,
    tls: HttpTlsPolicy,
    disclosure: HttpDisclosurePosture,
    branches: BranchHeaderPolicy,
    opened_sessions: Arc<AtomicU64>,
    drain: tokio::sync::Mutex<()>,
    closed: tokio::sync::Notify,
    live_worker: Mutex<Option<LiveWorker>>,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpServer<S, P> {
    pub fn builder(home: Home<P>, router: WorthHttpRouter<S, P>) -> WorthHttpServerBuilder<S, P> {
        WorthHttpServerBuilder::new(ServerOwner::Owned(home), router)
    }

    /// Serve a Home retained by the caller. HTTP shutdown drops its share after draining.
    pub fn builder_shared(
        home: Arc<Home<P>>,
        router: WorthHttpRouter<S, P>,
    ) -> WorthHttpServerBuilder<S, P> {
        WorthHttpServerBuilder::new(ServerOwner::Shared(home), router)
    }

    pub(super) fn from_builder(
        config: WorthHttpServerBuilder<S, P>,
    ) -> Result<Self, HttpServerError> {
        let limits = config.limits.validate()?;
        let (home, shared) = match config.owner {
            ServerOwner::Owned(home) => (Arc::new(home), false),
            ServerOwner::Shared(home) => (home, true),
        };
        let auth = config
            .auth
            .map(|auth| auth.admit(&home))
            .transpose()
            .map_err(|_| HttpServerError::AuthenticationConfiguration)?;
        let home = if shared {
            lifecycle::HomeCustody::Shared(home)
        } else {
            lifecycle::HomeCustody::Owned(home)
        };
        let tls = match config.tls {
            HttpTlsPolicy::Tls13(config) => {
                let mut config = (*config).clone();
                config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
                config.max_early_data_size = 0;
                HttpTlsPolicy::Tls13(Arc::new(config))
            }
            plaintext => plaintext,
        };
        Ok(Self {
            inner: Arc::new(Server {
                home: Mutex::new(home),
                router: config.router,
                limits,
                gate: HttpAdmissionGate::new(limits),
                auth,
                tls,
                disclosure: config.disclosure,
                branches: config.branches,
                opened_sessions: Arc::new(AtomicU64::new(0)),
                drain: tokio::sync::Mutex::new(()),
                closed: tokio::sync::Notify::new(),
                live_worker: Mutex::new(None),
            }),
        })
    }

    pub fn handle(&self) -> HttpServerHandle<S, P> {
        HttpServerHandle {
            inner: self.inner.clone(),
        }
    }

    /// Whether connections on this server require mutual TLS 1.3 and HTTP/2.
    pub fn requires_mutual_tls(&self) -> bool {
        matches!(self.inner.tls, HttpTlsPolicy::MutualTls13H2(_))
    }

    pub fn validate_bind_address(
        &self,
        address: std::net::SocketAddr,
    ) -> Result<(), HttpServerError> {
        self.inner.tls.check_address(address)
    }
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> Server<S, P> {
    fn home(&self) -> Option<Arc<Home<P>>> {
        match &*self.home.lock().unwrap() {
            lifecycle::HomeCustody::Owned(home) | lifecycle::HomeCustody::Shared(home) => {
                Some(home.clone())
            }
            _ => None,
        }
    }
}
