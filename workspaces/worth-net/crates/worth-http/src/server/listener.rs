use std::{net::SocketAddr, sync::Arc};

use tokio::{net::TcpListener, task::JoinHandle};
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::InstallableProgram;

use super::{admission::Phase, HttpServerError, WorthHttpServer};

/// Owns the accept loop. Dropping the listener stops accepting new sockets.
pub struct HttpListener {
    address: SocketAddr,
    task: JoinHandle<Result<(), HttpServerError>>,
}

impl HttpListener {
    pub fn local_addr(&self) -> SocketAddr {
        self.address
    }

    pub async fn wait(mut self) -> Result<(), HttpServerError> {
        (&mut self.task)
            .await
            .map_err(|_| HttpServerError::ListenerTask)?
    }
}

impl Drop for HttpListener {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpServer<S, P> {
    pub async fn listen(&self, address: SocketAddr) -> Result<HttpListener, HttpServerError> {
        self.validate_bind_address(address)?;
        let lease = self.inner.gate.listener()?;
        let listener = TcpListener::bind(address)
            .await
            .map_err(HttpServerError::Io)?;
        let address = listener.local_addr().map_err(HttpServerError::Io)?;
        let inner = self.inner.clone();
        let task = tokio::spawn(async move {
            let _lease = lease;
            let mut phase = inner.gate.subscribe();
            loop {
                let stream = tokio::select! {
                    biased;
                    _ = phase.wait_for(|phase| *phase != Phase::Serving) => return Ok(()),
                    accepted = listener.accept() => accepted.map_err(HttpServerError::Io)?.0,
                };
                if let Ok(lease) = inner.gate.connection() {
                    let inner = Arc::clone(&inner);
                    tokio::spawn(async move { inner.serve_admitted(stream, lease).await });
                }
            }
        });
        Ok(HttpListener { address, task })
    }
}
