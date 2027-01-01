//! Build a program with a single application dependency.
//!
//! ```
//! use worth::prelude::*;
//!
//! #[entity(name = "desk.item", edits(insert))]
//! pub struct Item { pub units: i64 }
//!
//! program! {
//!     pub struct Desk;
//!     name: "desk",
//!     declare: [Item],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
//! }
//! assert!(ProgramDecl::of::<Desk>()?.schema("desk.item").is_some());
//! # Ok::<(), DeclarationError>(())
//! ```
#![forbid(unsafe_code)]
#![doc = include_str!("../../../docs/build-an-application.md")]

/// Declarations, actions, sessions and typed observations.
pub mod prelude;
/// Routes, live delivery and generated clients.
#[cfg(feature = "http")]
pub use worth_http as http;
/// Job dispatch, admission, plugins and webhooks.
#[cfg(feature = "worker")]
pub use worth_jobs as worker;
/// Home construction, storage and installation.
pub use worth_query_open as open;
/// Operator capabilities and extension traits.
pub use worth_query_ops as ops;

/// In-memory fixtures and optional certification tools.
pub mod testing {
    #[cfg(feature = "testing")]
    pub use worth_devtools as devtools;
    // Synthetic index layouts for storage and history benchmarks.
    pub use worth_query_decl::{
        __macro::{Member, PartAt, Place, ScopeKind},
        lowering::{encode_column, IndexDecl, IndexKind, ProgramParts, WorthIndex},
    };
    pub use worth_query_open::{ManualClock, RamDisk, RamMedia};
}

/// Explicit opt-ins for manual bindings, integrations and platform work.
pub mod platform {
    pub use worth_query_decl::lowering::{
        Action, Batchable, CheckVerdict, Declares, Disclosed, Entity, FieldWriter, Footprint,
        FreshAuthentication, Latest, NoRefusal, Producer, ProgramScope, QuestionSpec,
        QuorumApproval, WorthProducer, WorthRow, WritableField,
    };
    pub use worth_query_decl::{advanced_naming, question, worth_part};
    pub use worth_query_host as host;
    #[cfg(feature = "worker")]
    pub use worth_sso as sso;
}

/// Paths used by generated code. Applications import the prelude.
#[doc(hidden)]
pub mod __private {
    #[cfg(feature = "http")]
    pub use worth_http;
    #[cfg(feature = "worker")]
    pub use worth_jobs;
    pub use {worth_query_decl, worth_query_host, worth_query_open};
}
