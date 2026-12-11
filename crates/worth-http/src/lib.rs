//! Typed JSON reads and writes, SSE and WebSocket delivery for one WORTH program.
//! All credentials are verified by the embedding service. Its authenticator
//! returns a directory key, never a principal chosen by the remote caller.
//!
//! ```
//! use worth_http::{HttpLimits, HttpAuthenticator, WorthHttpRouter, WorthHttpServer};
//! use worth_query_decl::WorthProgram;
//! use worth_query_host::Home;
//! fn service<P: WorthProgram>(
//!     home: Home<P>,
//!     routes: WorthHttpRouter<P>,
//!     credentials: impl HttpAuthenticator,
//! ) -> Result<WorthHttpServer<P>, worth_http::Error> {
//!     let limits = HttpLimits { max_connections: 64, ..HttpLimits::default() };
//!     WorthHttpServer::new(home, routes, credentials, limits)
//! }
//! ```
#![forbid(unsafe_code)]

mod admission;
mod codec;
mod connection;
mod error;
mod framing;
mod live;
mod reactor;
mod router;
mod server;
mod socket;
mod tls;
mod wire;

pub use admission::{BackpressurePolicy, HttpAuthenticator, HttpLimits};
pub use codec::{ActionCodec, GroupCodec, QueryCodec};
pub use error::Error;
pub use reactor::{ConnectionId, Progress, Reactor};
pub use router::WorthHttpRouter;
pub use server::WorthHttpServer;
pub use tls::TlsConfig;
pub use wire::{ExpectedHead, WorthBin, WorthFrame, MAX_FRAME_BYTES};
pub use worth_query_host::LiveStreamController;
