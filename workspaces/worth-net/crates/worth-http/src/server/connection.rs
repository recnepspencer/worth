use std::{convert::Infallible, net::SocketAddr, sync::Arc};

use http::{header, Version};
use hyper::service::service_fn;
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
        _lease: ConnectionLease,
    ) -> Result<(), HttpServerError>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        match &self.tls {
            HttpTlsPolicy::Tls13(config) => {
                let mut phase = self.gate.subscribe();
                let tls = tokio::select! {
                    biased;
                    _ = phase.wait_for(|phase| *phase != Phase::Serving) => return Ok(()),
                    result = tokio::time::timeout(self.limits.header_timeout, accept_tls(io, config.clone())) =>
                        result.map_err(|_| HttpServerError::TlsHandshake)??,
                };
                let connection = tls.get_ref().1;
                let certificates = connection.peer_certificates().map(Arc::from);
                let version = match connection.alpn_protocol() {
                    Some(b"h2") => Version::HTTP_2,
                    _ => Version::HTTP_11,
                };
                self.serve_http(tls, certificates, Some(version)).await
            }
            _ => self.serve_http(io, None, None).await,
        }
    }

    async fn serve_http<I>(
        self: &Arc<Self>,
        io: I,
        certificates: Option<PeerCertificates>,
        version: Option<Version>,
    ) -> Result<(), HttpServerError>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let service = service_fn(|request: http::Request<hyper::body::Incoming>| {
            let server = self.clone();
            let certificates = certificates.clone();
            async move {
                let version = request.version();
                let mut response = server.respond(request, certificates).await;
                if version != Version::HTTP_2 && server.gate.is_draining() {
                    response
                        .headers_mut()
                        .insert(header::CONNECTION, "close".parse().unwrap());
                }
                Ok::<_, Infallible>(response)
            }
        });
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
            .max_header_list_size(self.limits.max_header_bytes as u32)
            .max_concurrent_streams(u32::try_from(self.limits.max_requests).unwrap_or(u32::MAX));
        let builder = match version {
            Some(Version::HTTP_2) => builder.http2_only(),
            Some(_) => builder.http1_only(),
            None => builder,
        };
        let mut phase = self.gate.subscribe();
        let connection = builder.serve_connection(TokioIo::new(io), service);
        tokio::pin!(connection);
        tokio::select! {
            biased;
            _ = phase.wait_for(|phase| *phase != Phase::Serving) => connection.as_mut().graceful_shutdown(),
            result = &mut connection => return result.map_err(|_| HttpServerError::Connection),
        }
        tokio::select! {
            biased;
            _ = phase.wait_for(|phase| *phase == Phase::Forced) => Ok(()),
            result = &mut connection => result.map_err(|_| HttpServerError::Connection),
        }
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
