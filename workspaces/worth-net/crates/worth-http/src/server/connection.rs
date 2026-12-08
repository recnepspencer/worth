use std::{convert::Infallible, future::Future, net::SocketAddr, pin::Pin, sync::Arc};

use http::{header, StatusCode, Version};
use hyper::{
    server::conn::{http1, http2},
    service::service_fn,
};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto,
};
use rustls::{pki_types::CertificateDer, server::Acceptor, ProtocolVersion};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::LazyConfigAcceptor;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::InstallableProgram;

use super::{
    admission::{ConnectionLease, Phase},
    HttpServerError, HttpTlsPolicy, Server, WorthHttpServer,
};

pub(super) type PeerCertificates = Arc<[CertificateDer<'static>]>;

// Bound Hyper's receive queue while a streamed request waits on Store I/O.
const H2_STREAM_RECEIVE_WINDOW: u32 = 128 * 1024;
const H2_CONNECTION_RECEIVE_WINDOW: u32 = 256 * 1024;

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpServer<S, P> {
    /// Serve an owned HTTP connection over caller-supplied asynchronous I/O.
    pub async fn serve_io<I>(&self, io: I, peer: SocketAddr) -> Result<(), HttpServerError>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        self.inner.tls.check_address(peer)?;
        let lease = self.inner.gate.connection()?;
        self.inner.serve_admitted(io, lease).await
    }
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> Server<S, P> {
    pub(super) async fn serve_admitted<I>(
        self: &Arc<Self>,
        io: I,
        lease: ConnectionLease,
    ) -> Result<(), HttpServerError>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        match self.tls.tls_config() {
            Some(config) => {
                let mut phase = self.gate.subscribe();
                let tls = tokio::select! {
                    biased;
                    _ = phase.wait_for(|phase| *phase != Phase::Serving) => return Ok(()),
                    result = tokio::time::timeout(self.limits.header_timeout, accept_tls(io, config.clone())) =>
                        result.map_err(|_| HttpServerError::TlsHandshake)??,
                };
                let connection = tls.get_ref().1;
                let certificates = connection.peer_certificates().map(Arc::from);
                let version = match (&self.tls, connection.alpn_protocol()) {
                    (HttpTlsPolicy::MutualTls13H2(_), _) | (_, Some(b"h2")) => Version::HTTP_2,
                    _ => Version::HTTP_11,
                };
                self.serve_http(tls, certificates, Some(version), Arc::new(lease))
                    .await
            }
            _ => self.serve_http(io, None, None, Arc::new(lease)).await,
        }
    }

    async fn serve_http<I>(
        self: &Arc<Self>,
        io: I,
        certificates: Option<PeerCertificates>,
        version: Option<Version>,
        lease: Arc<ConnectionLease>,
    ) -> Result<(), HttpServerError>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let service = service_fn(|request: http::Request<hyper::body::Incoming>| {
            let server = self.clone();
            let certificates = certificates.clone();
            let lease = lease.clone();
            async move {
                let version = request.version();
                let mut response = server.respond(request, certificates, lease).await;
                if version != Version::HTTP_2
                    && response.status() != StatusCode::SWITCHING_PROTOCOLS
                    && server.gate.is_draining()
                {
                    response
                        .headers_mut()
                        .insert(header::CONNECTION, "close".parse().unwrap());
                }
                Ok::<_, Infallible>(response)
            }
        });
        let io = TokioIo::new(io);
        let phase = self.gate.subscribe();
        let header_bytes = self.limits.max_header_bytes;
        let requests = u32::try_from(self.limits.max_requests).unwrap_or(u32::MAX);
        match version {
            Some(Version::HTTP_2) => {
                let mut builder = http2::Builder::new(TokioExecutor::new());
                builder
                    .auto_date_header(false)
                    .timer(TokioTimer::new())
                    .initial_stream_window_size(H2_STREAM_RECEIVE_WINDOW)
                    .initial_connection_window_size(H2_CONNECTION_RECEIVE_WINDOW)
                    .max_header_list_size(header_bytes as u32)
                    .max_concurrent_streams(requests);
                let connection = builder.serve_connection(io, service);
                drain(connection, phase, |connection| {
                    connection.graceful_shutdown()
                })
                .await
            }
            Some(_) => {
                let mut builder = http1::Builder::new();
                builder
                    .auto_date_header(false)
                    .timer(TokioTimer::new())
                    .header_read_timeout(self.limits.header_timeout)
                    .max_buf_size(header_bytes.max(8192));
                let connection = builder.serve_connection(io, service).with_upgrades();
                drain(connection, phase, |connection| {
                    connection.graceful_shutdown()
                })
                .await
            }
            None => {
                let builder = self.detected();
                let connection = builder.serve_connection_with_upgrades(io, service);
                drain(connection, phase, |connection| {
                    connection.graceful_shutdown()
                })
                .await
            }
        }
    }

    fn detected(&self) -> auto::Builder<TokioExecutor> {
        let mut builder = auto::Builder::new(TokioExecutor::new());
        builder
            .http1()
            .auto_date_header(false)
            .timer(TokioTimer::new())
            .header_read_timeout(self.limits.header_timeout)
            .max_buf_size(self.limits.max_header_bytes.max(8192));
        builder
            .http2()
            .auto_date_header(false)
            .timer(TokioTimer::new())
            .initial_stream_window_size(H2_STREAM_RECEIVE_WINDOW)
            .initial_connection_window_size(H2_CONNECTION_RECEIVE_WINDOW)
            .max_header_list_size(self.limits.max_header_bytes as u32)
            .max_concurrent_streams(u32::try_from(self.limits.max_requests).unwrap_or(u32::MAX));
        builder
    }
}

async fn drain<C, E>(
    connection: C,
    mut phase: tokio::sync::watch::Receiver<Phase>,
    shutdown: impl FnOnce(Pin<&mut C>),
) -> Result<(), HttpServerError>
where
    C: Future<Output = Result<(), E>>,
{
    tokio::pin!(connection);
    tokio::select! {
        biased;
        _ = phase.wait_for(|phase| *phase != Phase::Serving) => shutdown(connection.as_mut()),
        result = &mut connection => return result.map_err(|_| HttpServerError::Connection),
    }
    tokio::select! {
        biased;
        _ = phase.wait_for(|phase| *phase == Phase::Forced) => Ok(()),
        result = &mut connection => result.map_err(|_| HttpServerError::Connection),
    }
}

async fn accept_tls<I>(
    io: I,
    config: Arc<rustls::ServerConfig>,
) -> Result<tokio_rustls::server::TlsStream<I>, HttpServerError>
where
    I: AsyncRead + AsyncWrite + Unpin,
{
    let hello = LazyConfigAcceptor::new(Acceptor::default(), io)
        .await
        .map_err(|_| HttpServerError::TlsHandshake)?;
    let mut wrong_version = false;
    let handshake = hello.into_stream_with(config, |connection| {
        wrong_version = connection.protocol_version() != Some(ProtocolVersion::TLSv1_3);
    });
    if wrong_version {
        return Err(HttpServerError::TlsVersionRefused);
    }
    handshake.await.map_err(|_| HttpServerError::TlsHandshake)
}
