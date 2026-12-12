//! Governed developer tools for WORTH homes. A [`DevToolsDock`] docks one
//! inspector on a [`worth_query_host::Session`]: it is woken only by
//! commits the session's principal can observe and moves of its rights,
//! and shows rows, history, branches and tapped transactions exactly as
//! the session discloses them — secrets as `<redacted>`, withheld fields
//! as withheld, hidden rows not at all — until it no longer may. A
//! [`TransactionTap`] records commits and, with
//! [`TransactionTapConfig::with_refusals`], typed refusals; a
//! [`SampledLive`] reports what each poll of a live query cost;
//! [`cause_panels`] tabulates why a field holds its value; a
//! [`SchemaCatalog`] lists what the program declares. Offline, a
//! [`StoreDirectory`] inspects, verifies, recovers (dry-run) and scrubs a
//! closed home's directory without changing a byte; the `worth-devtools`
//! binary prints its reports as text or `--json`.
//!
//! ```
//! # use std::sync::Arc;
//! use worth_devtools::{DevToolsDock, SchemaCatalog, TransactionTapConfig};
//! use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthSchema};
//! # use worth_query_host::{Ability, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock};
//! # use worth_query_host::{RamDisk, RamMedia, Rights, Run, ScopeKey, Timestamp, MAIN};
//! #[derive(Clone, WorthSchema)]
//! #[worth(entity = "notes.note")]
//! pub struct Note { pub title: BoundedString<64> }
//! #[derive(WorthAction)]
//! #[worth(action = "notes.write", writes(Note))]
//! pub struct WriteNote {}
//! worth_program! { pub struct Notes; name: "notes", entities: [Note], actions: [WriteNote], authorization: BranchAuthorization::all_from(RebacPolicy::new()) }
//! # let config = HomeConfig::new(HomeId::from_bytes([7; 16]), Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))), worth_query_host::CursorKey::new([7; 32]));
//! # let (home, _) = Home::<Notes>::open(RamMedia::new(&RamDisk::new()), config)?;
//! # let (governance, rights) = (home.governance(), Rights::of(&[Ability::Read, Ability::Write]));
//! # let ada = governance.register_principal(b"ada")?;
//! # governance.grant(&Grant::allow(governance.grant_id(b"ada"), ada, rights, GrantTarget::Scope(ScopeKey::new(0))))?;
//! # let on_main = Rights::of(&[Ability::Enter, Ability::Commit, Ability::Read]);
//! # governance.grant(&Grant::allow(governance.grant_id(b"ada@main"), ada, on_main, GrantTarget::Branch(MAIN)))?;
//! let session = home.session(ada)?;
//! let mut dock = DevToolsDock::attach(&home, TransactionTapConfig::new().with_refusals(), || {})?;
//! assert!(dock.refresh(&session)?, "the first refresh reads the home");
//! assert!(!dock.refresh(&session)?, "no wake, no read");
//! let note = Note { title: BoundedString::new("hello")? };
//! dock.tap().run(&session, "Add note", |s| s.act::<WriteNote, _>(Run::Fresh, ada, None, |w| w.insert(note.clone()))?.executed())?;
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
mod catalog;
mod causes;
mod dock;
mod error;
mod field;
mod json;
mod live;
mod panel;
mod refusal;
mod store;
mod tap;
mod viewer;

pub use catalog::{FieldEntry, NamedEntry, RelationEntry, SchemaCatalog, TableEntry};
pub use causes::cause_panels;
pub use dock::{BranchView, CommitView, DevToolsDock, DockModel, InspectorView, LineView};
pub use error::Error;
pub use field::{FieldCell, RowView, ABSENT, REDACTED, WITHHELD};
pub use live::{LiveFrame, LiveReport, LiveWork, SampledLive};
pub use panel::Panel;
pub use refusal::refusal_code;
pub use store::{
    Artifact, BlobCensus, Check, CheckStatus, RecoveryDryRun, RecoverySummary, ScrubRun, ScrubStep,
    StoreDirectory, StoreInspection, VerifyReport,
};
pub use tap::{TapOutcome, TapView, TransactionTap, TransactionTapConfig};
