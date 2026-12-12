//! Mutually authenticated binary streams for declared queries and observations.
//!
//! For heartbeats, register a declared channel with
//! [`WorthNetServer::register_report`] on the intended branch. Call
//! [`WorthNetClient::enroll`] on a fresh connection, then drive `step`
//! through the signed `UpToDate` response. Send one [`WorthNetClient::report`]
//! at a time and poll [`WorthNetClient::take_report_status`] after each
//! step. Reconnect before `lease_deadline` with the same sequence floor.
//! Only the latest connection can report. Unsubscribe or disconnect to
//! release it. A new principal registration starts a new floor.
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
mod replica;
mod server;
mod tls;
mod wire;

pub use client::WorthNetClient;
pub use daemon::{Shutdown, WorthNetDaemon};
pub use error::Error;
pub use projection::ProjectionStream;
pub use replica::{RegistrationStatus, ReplicaIssue, ReplicaRegistration};
pub use server::WorthNetServer;
pub use tls::Identity;
pub use wire::{WorthBin, WorthFrame, LIVE, MAX_FRAME_BYTES};
pub use worth_http::{ConnectionId, Progress, ProjectedRow, ProjectionValue, Scalar};
pub use worth_query_host::ReportStatus;
