//! Typed JSON reads and writes, SSE and WebSocket delivery for one WORTH program.
//! All credentials are verified by the embedding service. Its authenticator
//! returns a directory key, never a principal chosen by the remote caller.
//!
//! ```
//! # #[cfg(feature="http")] {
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
//! # }
//! ```
#![forbid(unsafe_code)]

#[cfg(feature = "http")]
mod admission;
mod binary;
mod caller;
#[cfg(feature = "http")]
mod client;
#[cfg(feature = "http")]
mod codec;
#[cfg(feature = "http")]
mod connection;
#[cfg(feature = "http")]
mod entity_id;
mod error;
mod flight;
#[cfg(feature = "http")]
mod framing;
#[cfg(feature = "http")]
mod live;
#[cfg(feature = "http")]
mod pending;
#[cfg(feature = "http")]
mod reactor;
#[cfg(feature = "http")]
mod router;
#[cfg(feature = "http")]
mod server;
mod slab_reactor;
#[cfg(feature = "http")]
mod socket;
mod source;
#[cfg(feature = "http")]
mod step_up;
mod tls;
#[cfg(feature = "http")]
mod wire;
mod worker;

#[cfg(feature = "http")]
pub use admission::{BackpressurePolicy, HttpAuthenticator, HttpLimits};
pub use binary::{BinaryCodec, BinaryFrame, ExpectedHead, MAX_FRAME_BYTES};
pub use binary::{ProjectedRow, ProjectionValue, Scalar};
pub use caller::{AuthenticatedCaller, CredentialStanding};
#[cfg(feature = "http")]
pub use client::{ClientBundle, ClientContract, ClientTarget, SyncReport};
#[cfg(feature = "http")]
#[doc(hidden)]
pub use codec::OutputJson;
pub use codec::{serialize_output, OutputField, QueryParams, WireOutput};
/// Contract planning uses the same error enum as the HTTP mount it describes.
#[cfg(feature = "http")]
pub use error::Error as ClientContractError;
pub use error::{Error, InputReason};
pub use flight::{SingleFlight, Unserved};
#[cfg(feature = "http")]
pub use framing::{append_query_param, matches_media_type};
#[cfg(feature = "http")]
pub use http::HeaderMap;
#[cfg(feature = "http")]
pub use reactor::Reactor;
#[cfg(feature = "http")]
pub use router::{table::path_parameter_eq, ActionRoute, BlobTarget, ReadRoute, WorthHttpRouter};
#[cfg(feature = "http")]
pub use server::WorthHttpServer;
pub use slab_reactor::{ConnectionId, Progress, RecordStats, SlabReactor};
pub use source::LiveSource;
#[cfg(feature = "http")]
pub use step_up::StepUpChallenge;
#[cfg(feature = "http")]
pub use tls::TlsConfig;
pub use tls::{post_quantum_provider, RecordLayer};
#[cfg(feature = "http")]
pub use wire::{WorthBin, WorthFrame};
pub use worker::{Finished, Worker};
pub use worth_query_decl::lowering::{Declares, Observed, PageSpec, Query};
pub use worth_query_decl::WorthProgram;
pub use worth_query_host::LiveStreamController;
pub use worth_signal::{Backoff, FlightPolicy, RetryLimit, RetryPolicy};
