use std::{io, net::SocketAddr};

use bytes::Bytes;
use http::{header, uri::PathAndQuery, Method, Request, StatusCode, Uri};
use http_body_util::Full;
use hyper::client::conn::http2;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::{pki_types::ServerName, ProtocolVersion};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    task::JoinHandle,
    time::{timeout_at, Instant},
};
use tokio_rustls::TlsConnector;

use super::framing::FramedRpcResponse;
use crate::mtls::MtlsClientConfig;
use crate::wire::{encode_frame, CONTENT_TYPE};

/// Owns one mutually authenticated, multiplexed HTTP/2 connection.
pub struct WorthNetClient {
    sender: Option<http2::SendRequest<Full<Bytes>>>,
    driver: JoinHandle<Result<(), hyper::Error>>,
    authority: http::uri::Authority,
}

impl WorthNetClient {
    pub async fn connect(
        address: SocketAddr,
        server_dns_name: &str,
        tls: MtlsClientConfig,
        deadline: Instant,
    ) -> Result<Self, WorthNetClientError> {
        timeout_at(deadline, async {
            let io = TcpStream::connect(address)
                .await
                .map_err(WorthNetClientError::Io)?;
            Self::connect_io_inner(io, server_dns_name, tls).await
        })
        .await
        .map_err(|_| WorthNetClientError::Deadline)?
    }

    /// Open the same authenticated protocol over a caller-supplied byte stream.
    pub async fn connect_io<I>(
        io: I,
        server_dns_name: &str,
        tls: MtlsClientConfig,
        deadline: Instant,
    ) -> Result<Self, WorthNetClientError>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        timeout_at(deadline, Self::connect_io_inner(io, server_dns_name, tls))
            .await
            .map_err(|_| WorthNetClientError::Deadline)?
    }

    async fn connect_io_inner<I>(
        io: I,
        server_dns_name: &str,
        tls: MtlsClientConfig,
    ) -> Result<Self, WorthNetClientError>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let server_name = ServerName::try_from(server_dns_name.to_owned())
            .map_err(|_| WorthNetClientError::InvalidServerName)?;
        let ServerName::DnsName(_) = &server_name else {
            return Err(WorthNetClientError::InvalidServerName);
        };
        let authority = server_dns_name
            .parse()
            .map_err(|_| WorthNetClientError::InvalidServerName)?;
        let io = TlsConnector::from(tls.into_rustls())
            .connect(server_name, io)
            .await
            .map_err(WorthNetClientError::Io)?;
        let connection = io.get_ref().1;
        if connection.protocol_version() != Some(ProtocolVersion::TLSv1_3)
            || connection.alpn_protocol() != Some(b"h2")
        {
            return Err(WorthNetClientError::Protocol);
        }
        let (sender, driver) = http2::handshake(TokioExecutor::new(), TokioIo::new(io)).await?;
        Ok(Self {
            sender: Some(sender),
            driver: tokio::spawn(driver),
            authority,
        })
    }

    /// Open a framed RPC on the authenticated origin. Each request sends one frame.
    pub async fn open_rpc(
        &self,
        target: PathAndQuery,
        payload: &[u8],
        deadline: Instant,
    ) -> Result<FramedRpcResponse, WorthNetClientError> {
        let request = self.rpc_request(target, payload)?;
        let mut sender = self.sender.as_ref().expect("live client").clone();
        let response = timeout_at(deadline, sender.send_request(request))
            .await
            .map_err(|_| WorthNetClientError::Deadline)??;
        if !response.status().is_success() {
            return Err(WorthNetClientError::Refused(response.status()));
        }
        if response
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|value| value.as_bytes())
            != Some(CONTENT_TYPE.as_bytes())
        {
            return Err(WorthNetClientError::Protocol);
        }
        Ok(FramedRpcResponse::new(response.into_body()))
    }

    fn rpc_request(
        &self,
        target: PathAndQuery,
        payload: &[u8],
    ) -> Result<Request<Full<Bytes>>, WorthNetClientError> {
        let uri = Uri::builder()
            .scheme("https")
            .authority(self.authority.clone())
            .path_and_query(target)
            .build()
            .map_err(|_| WorthNetClientError::Protocol)?;
        Ok(Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, CONTENT_TYPE)
            .body(Full::new(
                encode_frame(payload).map_err(|_| WorthNetClientError::FrameTooLarge)?,
            ))
            .expect("fixed RPC headers and validated URI"))
    }

    /// Release the connection and join its driver. If the deadline elapses,
    /// cancel active streams and wait for the driver to be dropped.
    pub async fn close(mut self, deadline: Instant) -> Result<(), WorthNetClientError> {
        self.sender.take();
        match timeout_at(deadline, &mut self.driver).await {
            Ok(result) => result.map_err(|_| WorthNetClientError::Driver)??,
            Err(_) => {
                self.driver.abort();
                let _ = (&mut self.driver).await;
                return Err(WorthNetClientError::Deadline);
            }
        }
        Ok(())
    }
}

impl Drop for WorthNetClient {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

#[derive(Debug)]
pub enum WorthNetClientError {
    Deadline,
    Driver,
    InvalidServerName,
    Io(io::Error),
    Http(hyper::Error),
    FrameTooLarge,
    TruncatedFrame,
    Protocol,
    Refused(StatusCode),
}

impl From<hyper::Error> for WorthNetClientError {
    fn from(error: hyper::Error) -> Self {
        Self::Http(error)
    }
}

impl std::fmt::Display for WorthNetClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Http(error) => error.fmt(formatter),
            outcome => write!(formatter, "{outcome:?}"),
        }
    }
}

impl std::error::Error for WorthNetClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Http(error) => Some(error),
            _ => None,
        }
    }
}
