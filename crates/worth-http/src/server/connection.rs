//! One accepted connection: the TLS 1.3 handshake (when configured), the
//! verified peer's SPIFFE id, and HTTP/2 served until the client leaves,
//! the gate closes (a graceful `GOAWAY`) or the server aborts (dropped).

use std::convert::Infallible;
use std::sync::Arc;

use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;

use crate::admission::{AdmissionPhase, AdmissionSnapshot};
use crate::router::{dispatch, Shared};
use crate::tls::spiffe_id;

/// Serves `stream` until it ends, the gate closes or `abort` fires.
pub(super) async fn serve<P: 'static>(
    shared: Arc<Shared<P>>,
    stream: TcpStream,
    tls: Option<TlsAcceptor>,
    abort: watch::Receiver<bool>,
) {
    match tls {
        None => http(shared, stream, None, abort).await,
        Some(acceptor) => {
            let Ok(secured) = acceptor.accept(stream).await else {
                return;
            };
            // A verified certificate naming no SPIFFE id is an empty id,
            // which no authenticator maps.
            let peer = secured
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|chain| chain.first())
                .map(|leaf| Arc::<str>::from(spiffe_id(leaf.as_ref()).unwrap_or_default()));
            http(shared, secured, peer, abort).await;
        }
    }
}

async fn http<P: 'static, I>(
    shared: Arc<Shared<P>>,
    io: I,
    peer: Option<Arc<str>>,
    mut abort: watch::Receiver<bool>,
) where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut gate = shared.gate.watch();
    let service = service_fn(move |request| {
        let shared = shared.clone();
        let peer = peer.clone();
        async move { Ok::<_, Infallible>(dispatch(shared, peer, request).await) }
    });
    let mut builder = http2::Builder::new(TokioExecutor::new());
    builder.auto_date_header(false);
    let connection = builder.serve_connection(TokioIo::new(io), service);
    tokio::pin!(connection);
    tokio::select! {
        served = connection.as_mut() => {
            if served.is_err() {
                // The peer broke the connection; nothing is owed to it.
            }
        }
        () = closed(&mut gate) => {
            connection.as_mut().graceful_shutdown();
            tokio::select! {
                _ = connection.as_mut() => {}
                () = aborted(&mut abort) => {}
            }
        }
        () = aborted(&mut abort) => {}
    }
}

async fn closed(gate: &mut watch::Receiver<AdmissionSnapshot>) {
    if gate
        .wait_for(|state| state.phase == AdmissionPhase::Closed)
        .await
        .is_err()
    {
        // The gate is gone with its server.
    }
}

pub(super) async fn aborted(abort: &mut watch::Receiver<bool>) {
    if abort.wait_for(|aborted| *aborted).await.is_err() {
        // The handle is gone; nothing will abort.
        std::future::pending::<()>().await;
    }
}
