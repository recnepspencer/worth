//! Mutually authenticated binary live delivery for declared WORTH queries.
//!
//! ```
//! use worth_net::{Error, ProjectionStream, WorthNetClient};
//! use worth_http::{Declares, WorthQuery};
//! fn subscribe<P, Q: WorthQuery>(
//!     client: &mut WorthNetClient<P>,
//!     query: ProjectionStream<Q>,
//! ) -> Result<(), Error>
//! where P: Declares<Q> {
//!     client.subscribe(query, None)?;
//!     Ok(())
//! }
//! ```
#![forbid(unsafe_code)]

mod client;
mod daemon;
mod error;
mod lease;
mod projection;
mod queue;
mod server;
mod tls;
mod wire;

pub use client::WorthNetClient;
pub use daemon::{Shutdown, WorthNetDaemon};
pub use error::Error;
pub use projection::ProjectionStream;
pub use server::WorthNetServer;
pub use tls::Identity;
pub use wire::{WorthBin, WorthFrame, LIVE, MAX_FRAME_BYTES};
pub use worth_http::{ConnectionId, Progress, ProjectedRow, ProjectionValue, Scalar};
