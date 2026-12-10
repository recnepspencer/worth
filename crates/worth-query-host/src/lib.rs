//! The consumer front door of WORTH: one [`Home`] per program, opened on
//! any [`Media`] (a directory or RAM) under one [`HomeConfig`]; one
//! [`Session`] per principal with explicit read authority; immutable,
//! shareable [`PinnedSnapshot`]s; flat batches checked by the program's
//! invariants; branches, merges, a history tree, gestures, keyset-paged
//! queries, live change streams and managed compute. Every read is
//! disclosed to its principal, and a hidden row answers exactly as an
//! absent one. Consumers depend on this crate and `worth-query-decl` only.
//!
//! ```
//! use std::sync::Arc;
//! use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthSchema};
//! use worth_query_host::{Ability, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock};
//! use worth_query_host::{RamDisk, RamMedia, ReadAccess, Rights, ScopeKey, Timestamp};
//! #[derive(WorthSchema)]
//! #[worth(entity = "notes.note")]
//! pub struct Note { pub title: BoundedString<64> }
//! worth_program! { pub struct Notes; name: "notes", entities: [Note], authorization: BranchAuthorization::all_from(RebacPolicy::new()) }
//! let config = HomeConfig::new(HomeId::from_bytes([7; 16]), Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))));
//! let (home, _) = Home::<Notes>::open(RamMedia::new(&RamDisk::new()), config)?;
//! let ada = home.governance().register_principal(b"ada")?;
//! let rights = Rights::of(&[Ability::Read, Ability::Write]);
//! home.governance().grant(&Grant::allow(home.governance().grant_id(b"ada"), ada, rights, GrantTarget::Scope(ScopeKey::new(0))))?;
//! let session = home.session(ada)?;
//! let (note, _) = session.batch()?.run(|w| w.insert(Note { title: BoundedString::new("hello")? }))?;
//! assert_eq!(session.get(note)?.title.as_str(), "hello");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

mod compute;
mod config;
mod diagnostics;
mod disclose;
mod error;
mod gesture;
mod history;
mod home;
mod journal;
mod lifecycle;
mod live;
mod query;
mod read;
mod schema;
mod session;
mod write;

pub use compute::{JobContext, ManagedComputeJob};
pub use config::HomeConfig;
pub use diagnostics::{Diagnostics, TransactionEvent, TransactionFeed, TransactionKind};
pub use disclose::DisclosedEntity;
pub use error::{CursorRefusal, Error};
pub use gesture::WorkspaceGesture;
pub use history::{Bookmark, HistoryLine, HistoryStep};
pub use home::{Governance, Home, HomeStorage, PrincipalId};
pub use journal::CommitRecord;
pub use lifecycle::{Disclosure, FrontDoorOp, FrontDoorStageSpec};
pub use live::{ChangeDelivery, ChangeStream};
pub use query::{Cursor, Probe, QueryPage, QueryPlan, Ranked};
pub use read::{PinnedSnapshot, ReadAccess};
pub use session::{
    reveal_intent, BlobSlot, BlobUpload, ChangeKind, MergeApproval, MergeReview, RowChange,
    SecretSlot, Session, SessionBlobs, SessionBranches, SessionSecrets, SessionUndo,
};
pub use write::{action_intent, Batch, Committed, Write};

pub use worth_authz::{
    Ability, AuthChallengePolicy, AuthenticatedEvent, BranchProtection, DisclosedField,
    FieldAccess, FreshAuthIssuer, FreshAuthProof, FreshAuthRequest, FreshAuthenticator, Grant,
    GrantTarget, IntentDigest, Rights,
};
pub use worth_exec::{
    CancellationSource, ChargedBytes, ExecutionBudget, ExecutionRequestPolicy, ExecutionStop, Work,
    WorkLedger,
};
pub use worth_id::{BranchId, CommitId, EntityId, HomeId, ScopeKey, Stamp, TableId};
pub use worth_merge::MergePlanDigest;
pub use worth_relational::{
    Birth, ConflictKind, DisclosureFingerprint, DurabilityPolicy, EntityName, Fence,
    ForkGrantCeiling, HolderCensus, KeyedOutcome, MemoTag, MergeConflict, MergePosture, NameInput,
    NameSelection, NamingBatch, OfEntity, OpenReport, PrincipalPolicy, Receipt, Resolutions,
    ResolvedName, Side, SplitPosture, WalkDirection, MAIN,
};
pub use worth_store::{
    BlobReader, CacheStats, FsMedia, LeaseId, Media, MediaCounterSnapshot, RamDisk, RamMedia,
    ReclaimLimits, ReclaimReport, ScrubReport, SharedCachePool, StorageBudgetEnvelope,
};
pub use worth_value::{
    BlobRef, Clock, KeyProvider, KeyVersion, KmsScope, LocalKmsProvider, ManualClock,
    RevealedSecret, SystemClock, Timestamp, Value,
};
