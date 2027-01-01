//! Governed developer tools for WORTH homes. A [`DevToolsDock`] docks one
//! inspector on a [`worth_query_host::Session`]: it is woken only by
//! commits the session's principal can observe, never polls, and shows
//! rows, history, branches and tapped transactions exactly as the session
//! discloses them — secrets as `<redacted>`, withheld fields as withheld,
//! hidden rows not at all. A [`TransactionTap`] records commits and, with
//! [`TransactionTapConfig::with_refusals`], typed refusals in a bounded
//! ring; a [`SchemaCatalog`] lists what the program declares. Offline, a
//! [`StoreDirectory`] inspects, verifies, recovers (dry-run) and scrubs a
//! closed home's directory without changing a byte; the `worth-devtools`
//! binary prints its reports as text or `--json`. For tests,
//! [`check_provider`] runs a provider's effect driver against delayed
//! sends, lost replies and power losses, and [`check_admission_plugin`]
//! certifies a plugin that admits work: its driver, then that no stale,
//! revoked, out-of-order or forked result lands and that it reads nothing
//! outside its purpose. [`check_workload_admission_plugin`] certifies a
//! plugin that only runs jobs, as a workload principal and without
//! webhooks, and reports the checks that do not apply to it as such.
//!
//! ```
//! # use std::sync::Arc;
//! use worth_devtools::{DevToolsDock, SchemaCatalog, TransactionTapConfig};
//! use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity};
//! # use worth_query_decl::Ability;
//! # use worth_query_host::{Draft, Error, Grant, GrantTarget, HomeId, MAIN};
//! # use worth_query_decl::{Rights, ScopeKey, Timestamp};
//! # use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
//! #[derive(Clone, WorthEntity)]
//! #[worth(name = "notes.note")]
//! pub struct Note { pub title: BoundedString<64> }
//! #[worth_query_host::action(name = "notes.write", writes(Note))]
//! pub fn write_note(w: &mut Draft<'_, Notes, WriteNote>, title: BoundedString<64>) -> Result<EntityRef<Note>, Error> {
//!     w.insert(Note { title })
//! }
//! worth_program! { pub struct Notes; name: "notes", declare: [Note, WriteNote], authorization: BranchAuthorization::all_from(RebacPolicy::new()) }
//! # let config = HomeConfig::new(HomeId::from_bytes([7; 16]), Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))), CursorKey::new([7; 32]));
//! # let (home, _) = HomeBuilder::<Notes>::new(RamMedia::new(&RamDisk::new()), config).open()?;
//! # let rights = Rights::of(&[Ability::Read, Ability::Write]);
//! # let ada = home.govern(|tx| tx.set_principal(b"ada", true))?.0;
//! # home.govern(|tx| tx.grant(&Grant::allow(worth_query_host::grant_named(b"ada"), ada, rights, GrantTarget::Scope(ScopeKey::DEFAULT))))?;
//! # let on_main = Rights::of(&[Ability::Enter, Ability::Commit, Ability::Read]);
//! # home.govern(|tx| tx.grant(&Grant::allow(worth_query_host::grant_named(b"ada@main"), ada, on_main, GrantTarget::Branch(MAIN))))?;
//! let session = home.session(ada)?;
//! let mut dock = DevToolsDock::attach(&home, TransactionTapConfig::new().with_refusals(), || {})?;
//! assert!(dock.refresh(&session)?, "the first refresh reads the home");
//! assert!(!dock.refresh(&session)?, "no wake, no read");
//! let title = BoundedString::new("hello")?;
//! dock.tap().run(&session, "Add note", |s| s.act(WriteNote { title: title.clone() }).map_err(worth_query_host::Error::from))?;
//! assert!(dock.refresh(&session)?, "the visible commit woke the dock");
//! let view = dock.model().view.as_ref().expect("refreshed");
//! assert_eq!((view.changes.len(), view.transactions.len()), (1, 1));
//! assert_eq!(SchemaCatalog::of(&home).table("notes.note").map(|t| t.fields.len()), Some(1));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

mod audit;
pub use audit::{
    AuditSummary, AuditVerifier, EvidenceCoverage, ExpectedInterval, GateEvidence,
    TrustedAuditPolicy, VerifiedHistory,
};
pub use worth_query_host::Value;
mod catalog;
mod dock;
mod error;
mod field;
mod json;
mod live;
mod provider;
mod store;
mod tap;

pub use catalog::{FieldEntry, NamedEntry, RelationEntry, SchemaCatalog, TableEntry};
pub use dock::{
    BranchView, CommitView, DevToolsDock, DockModel, DockPolicy, HealthView, InspectorView,
    LineView,
};
pub use error::{AuditLocation, Error};
pub use field::{FieldCell, RowView, ABSENT, REDACTED, WITHHELD};
pub use live::{LiveFrame, LiveReport, LiveWork};
pub use provider::{
    check_admission_plugin, check_provider, check_workload_admission_plugin, AdmissionCheck,
    AdmissionFault, AdmissionFinding, AdmissionLease, AdmissionPluginBench, AdmissionReport,
    AdmissionWorld, Inapplicable, ProviderBench, ProviderCheck, ProviderFault, ProviderFinding,
    ProviderReport, QuarantineObservation, SandboxProvider, WorkloadAdmissionBench,
    WorkloadAdmissionCheck, WorkloadAdmissionFault, WorkloadAdmissionOutcome,
    WorkloadAdmissionReport, WorkloadAdmissionStatus, WorkloadAdmissionWorld,
};
pub use store::{
    Artifact, BlobCensus, Check, CheckStatus, RecoveryDryRun, RecoverySummary, ScrubRun, ScrubStep,
    StoreDirectory, StoreInspection, VerifyReport,
};
pub use tap::{TapOutcome, TapView, TransactionTap, TransactionTapConfig, WorkMetrics};
