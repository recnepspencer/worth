//! Build a program on a directory or in-memory store. Bind its declared
//! implementations before opening. A successful open returns a running
//! [home](worth_query_host::Home) and an [open report](OpenReport).
//!
//! ```
//! use std::sync::Arc;
//! use worth_query_decl::{
//!     worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, Rights,
//!     ScopeKey, Timestamp, WorthEntity,
//! };
//! use worth_query_host::{
//!     grant_named, Draft, Error, Grant, GrantTarget, HomeId, MAIN,
//! };
//! use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
//! #[derive(WorthEntity)]
//! #[worth(name = "notes.note")]
//! pub struct Note {
//!     pub title: BoundedString<64>,
//! }
//! #[worth_query_host::action(name = "notes.write", writes(Note))]
//! pub fn write_note(
//!     d: &mut Draft<'_, Notes, WriteNote>,
//!     title: BoundedString<64>,
//! ) -> Result<EntityRef<Note>, Error> {
//!     d.insert(Note { title })
//! }
//! worth_program! {
//!     pub struct Notes;
//!     name: "notes",
//!     declare: [Note, WriteNote],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
//! }
//! let config = HomeConfig::new(
//!     HomeId::from_bytes([7; 16]),
//!     Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
//!     CursorKey::new([7; 32]),
//! );
//! let (home, _) = HomeBuilder::<Notes>::new(RamMedia::new(&RamDisk::new()), config).open()?;
//! let ada = home.govern(|tx| tx.set_principal(b"ada", true))?.0;
//! let rights = Rights::of(&[Ability::Read, Ability::Write]);
//! home.govern(|tx| tx.grant(&Grant::allow(grant_named(b"ada"), ada, rights, GrantTarget::Scope(ScopeKey::DEFAULT))))?;
//! home.govern(|tx| tx.grant(&Grant::allow(grant_named(b"ada@main"), ada, Rights::of(&[Ability::Enter, Ability::Commit]), GrantTarget::Branch(MAIN))))?;
//! let session = home.session(ada)?;
//! let note = session
//!     .act(WriteNote { title: BoundedString::new("hello")? })?;
//! assert_eq!(session.pin()?.row(note)?.title.as_str(), "hello");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

mod builder;
mod isolated;

pub use builder::{
    AutoInstall, HomeBuilder, InstallEntries, InstallParts, PairDetail, PartBuilder,
    RecoveryOptions,
};
pub use isolated::{IsolatedHome, RestoreReport};
pub use worth_authz::{AuthenticatedEvent, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator};
pub use worth_exec::ExecutionRequestPolicy;
pub use worth_home::{
    CheckpointReport, DeliveryPolicy, LaterAuthority, LaterRevocations, MaintenancePolicy,
    MemoBudget, OpenReport, PrefixReport, RetainedEffects, SchedulePolicy,
};
pub use worth_query_decl::lowering::{
    ChangedKey, Delta, Follow, LinkChange, LinkDelta, Row, RuleChanges, Watch,
};
pub use worth_query_host::Error;
pub use worth_query_runtime::{
    AnswerRejection, CaseOutput, CommitLogPage, CommitRecord, CursorKey, ExecutionProfile,
    HomeConfig, InstalledRelease, OpenErrorExt, QueryPolicy, ReadReplica, ReplicaRoutingPolicy,
    ReplicaSite, UploadedParts, VerifiedBase, VerifiedPrefix,
};
/// Manual lineage plans for address-only emissions.
pub mod advanced_naming {
    pub use worth_query_settle::NamePlan;
}
pub use worth_query_settle::{
    Below, Departing, EarlierReads, PathStep, ProducerReads, ProducerStop, Reached, RowSet, Slot,
    Unproduced,
};
pub use worth_relational::{
    EffectRetry, MergePosture, RelationalLimits, RolloutPosture, SplitPosture, MAX_FOLLOW_NODES,
};
pub use worth_store::{
    BatchingPolicy, BirthKey, DirectoryMode, FsMedia, Media, RamDisk, RamMedia, RecoveryLimits,
    RecoveryPoint, ReplicaConfig, SharedCachePool, StorageCache, StoragePolicy, StoreSource,
    TailFence,
};
pub use worth_value::{
    Clock, Footprint, KeyProvider, KeyVersion, KmsScope, LocalKmsProvider, ManualClock, SystemClock,
};
