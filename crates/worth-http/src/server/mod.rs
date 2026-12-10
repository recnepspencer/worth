//! The server: one listener over one home and one router, its admission
//! gate, and the handle that drains and shuts it down. The drain closes
//! the gate to new work, ends every live stream and aborts every parked
//! upload, and waits only for those, which end on their own; shutdown
//! then waits for in-flight requests and closes the gate. Neither waits
//! on a client: `abort` drops every connection, and with them every
//! permit and staged upload they held.

mod connection;

use std::net::SocketAddr;
use std::sync::Arc;

use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use worth_query_host::Home;

use crate::admission::{AdmissionPhase, HttpAdmissionGate};
use crate::blobs::UploadTable;
use crate::config::HttpServerConfig;
use crate::error::Error;
use crate::router::{HttpRouter, Shared};

/// What a drain released.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DrainReport {
    /// Parked uploads aborted, their staging leases released.
    pub aborted_uploads: usize,
}

/// A configured server, ready to bind.
pub struct HttpServer<P> {
    shared: Arc<Shared<P>>,
    tls: Option<TlsAcceptor>,
}

impl<P: 'static> HttpServer<P> {
    /// Serves `router` over `home` under `config`; refuses TLS material
    /// that does not build.
    pub fn new(
        home: Home<P>,
        router: HttpRouter<P>,
        config: HttpServerConfig,
    ) -> Result<Self, Error> {
        let tls = match &config.tls {
            Some(tls) => Some(TlsAcceptor::from(tls.server_config()?)),
            None => None,
        };
        let shared = Arc::new(Shared {
            home,
            router,
            config,
            gate: HttpAdmissionGate::new(),
        });
        Ok(Self { shared, tls })
    }

    /// Binds `address` and serves until the handle shuts the server down.
    pub async fn bind(self, address: SocketAddr) -> Result<HttpServerHandle, Error> {
        self.shared.config.check_bind(address)?;
        let listener = TcpListener::bind(address).await?;
        let local = listener.local_addr()?;
        let (abort, aborting) = watch::channel(false);
        let uploads = self.shared.router.upload_tables();
        let gate = self.shared.gate.clone();
        let accept = tokio::spawn(accept(listener, self.shared, self.tls, aborting));
        Ok(HttpServerHandle {
            local,
            gate,
            uploads,
            abort,
            accept,
        })
    }
}

async fn accept<P: 'static>(
    listener: TcpListener,
    shared: Arc<Shared<P>>,
    tls: Option<TlsAcceptor>,
    abort: watch::Receiver<bool>,
) {
    let mut gate = shared.gate.watch();
    let mut stop = abort.clone();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                if let Ok((stream, _)) = accepted {
                    tokio::spawn(connection::serve(shared.clone(), stream, tls.clone(), abort.clone()));
                }
            }
            _ = gate.wait_for(|state| state.phase == AdmissionPhase::Closed) => return,
            () = connection::aborted(&mut stop) => return,
        }
    }
}

/// The running server's handle.
pub struct HttpServerHandle {
    local: SocketAddr,
    gate: HttpAdmissionGate,
    uploads: Vec<Arc<UploadTable>>,
    abort: watch::Sender<bool>,
    accept: JoinHandle<()>,
}

impl HttpServerHandle {
    /// The address the listener bound.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// The server's admission gate.
    pub fn gate(&self) -> &HttpAdmissionGate {
        &self.gate
    }

    /// Stops admitting new work: new requests answer `503`, every live
    /// stream ends and every parked upload is aborted. Returns once the
    /// streams have ended; in-flight requests continue.
    pub async fn drain(&self) -> DrainReport {
        self.gate.drain();
        let tables = self.uploads.clone();
        let aborted =
            tokio::task::spawn_blocking(move || tables.iter().map(|t| t.abort_all()).sum())
                .await
                .unwrap_or_default();
        self.gate.wait_for(|state| state.streams == 0).await;
        DrainReport {
            aborted_uploads: aborted,
        }
    }

    /// Drains, waits for in-flight requests, closes the gate and stops the
    /// listener; every connection then ends with a graceful `GOAWAY`. A
    /// client that never finishes its request holds this open: race it
    /// against a deadline and call [`HttpServerHandle::abort`].
    pub async fn shutdown(&self) -> Result<DrainReport, Error> {
        let report = self.drain().await;
        loop {
            self.gate.wait_for(|state| state.is_idle()).await;
            if self.gate.close() {
                break;
            }
        }
        Ok(report)
    }

    /// Drops every connection and the listener now: in-flight requests
    /// end, releasing their permits and aborting their staged uploads.
    pub fn abort(&self) {
        self.abort.send_replace(true);
        self.accept.abort();
    }
}
