//! The HTTP/2 edge of a WORTH home. A [`HttpRouter`] maps typed routes
//! onto one program: queries read one pinned, disclosed head; actions
//! write one batch (once per `Idempotency-Key`); streams follow disclosed
//! changes as server-sent events; signed webhooks run once per message
//! through `Session::run_with_key`; uploads stage resumable blobs; and
//! downloads serve byte ranges of a blob field only once the row and field
//! are disclosed. An [`HttpServer`] serves it over TLS 1.3 with hybrid
//! post-quantum key exchange, authenticating each request from its mTLS
//! SPIFFE id or bearer token, never from a header the caller chose, and
//! drains through an [`HttpAdmissionGate`]. Every refusal is an RFC 9457
//! [`ProblemDetails`] in which hidden and absent rows look alike.
//!
//! ```
//! # use std::sync::Arc;
//! # use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthSchema};
//! # use worth_query_host::{Home, HomeConfig, HomeId, ManualClock, RamDisk, RamMedia, Timestamp};
//! # #[derive(WorthSchema)]
//! # #[worth(entity = "notes.note")]
//! # pub struct Note { pub title: BoundedString<64> }
//! # worth_program! { pub struct Notes; name: "notes", entities: [Note], authorization: BranchAuthorization::all_from(RebacPolicy::new()) }
//! # let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
//! # let (home, _) = Home::<Notes>::open(RamMedia::new(&RamDisk::new()), HomeConfig::new(HomeId::from_bytes([7; 16]), clock))?;
//! # let ada = home.governance().register_principal(b"ada")?;
//! # let runtime = tokio::runtime::Builder::new_current_thread().enable_io().build()?;
//! use worth_http::{entity_hex, Authenticator, HttpResponse, HttpRouter, HttpServer, HttpServerConfig};
//! use worth_query_host::ReadAccess;
//!
//! let router = HttpRouter::<Notes>::new()
//!     .query("/notes/{id}", |request, notes| {
//!         let note = notes.get(request.entity_ref::<Note>("id")?)?;
//!         Ok(HttpResponse::ok("text/plain", note.title.as_str().to_owned()))
//!     })?
//!     .action("/notes", |request, write| {
//!         let note = write.insert(Note { title: BoundedString::new(String::from_utf8_lossy(request.body()))? })?;
//!         Ok(HttpResponse::json(format!("{{\"id\":\"{}\"}}", entity_hex(note.id()))))
//!     })?
//!     .stream("/live")?;
//! let auth = Authenticator::new().bearer(move |token| (token == "ada-token").then_some(ada));
//! let server = HttpServer::new(home, router, HttpServerConfig::plaintext_loopback(auth))?;
//! runtime.block_on(async {
//!     let handle = server.bind("127.0.0.1:0".parse()?).await?;
//!     handle.shutdown().await?;
//! #   Ok::<(), Box<dyn std::error::Error>>(())
//! })?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

mod admission;
mod auth;
mod blobs;
mod branch;
mod config;
mod error;
mod live;
mod message;
mod problem;
mod router;
mod server;
mod tls;
mod webhook;

pub use admission::{
    AdmissionKind, AdmissionPermit, AdmissionPhase, AdmissionSnapshot, HttpAdmissionGate,
};
pub use auth::Authenticator;
pub use branch::{BranchHeaderPolicy, BRANCH_HEADER};
pub use config::HttpServerConfig;
pub use error::Error;
pub use message::{entity_hex, parse_entity_hex, HttpResponse, RouteRequest};
pub use problem::{ProblemDetails, ProblemKind};
pub use router::HttpRouter;
pub use server::{DrainReport, HttpServer, HttpServerHandle};
pub use tls::{PqTlsPolicy, TlsConfig};
pub use webhook::{
    WebhookDelivery, WebhookEnvelope, WebhookRoute, WebhookSignature, WebhookTenant,
    WebhookVerifier,
};

pub use http::{HeaderName, HeaderValue, Method, StatusCode};
