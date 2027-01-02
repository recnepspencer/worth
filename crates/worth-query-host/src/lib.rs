//! The userland runtime front door of WORTH: [`Home`], [`Session`],
//! [`ReadHead`], [`Draft`], branches, merges,
//! history trees, keyset-paged queries, live queries, managed compute, and
//! the opaque 8-byte [`Error`].
//!
//! Opening and configuring homes lives in `worth-query-open`; operator
//! workers, schedules, backup/archive, maintenance, diagnostics, and read
//! replicas live in `worth-query-ops`.
//!
//! ```
//! use worth_query_decl::{
//!     worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, entity,
//! };
//! use worth_query_host::{read, Answer, Draft, Error, Reads, Session};
//! #[entity(name = "notes.note")]
//! pub struct Note {
//!     pub title: BoundedString<64>,
//! }
//! #[worth_query_host::action(name = "notes.write", writes(Note))]
//! pub fn write_note(
//!     draft: &mut Draft<'_, Notes, WriteNote>,
//!     title: BoundedString<64>,
//! ) -> Result<EntityRef<Note>, Error> {
//!     draft.insert(Note { title })
//! }
//! #[read(program = Notes, name = "notes.title")]
//! pub fn note_title(r: &Reads, note: EntityRef<Note>) -> Answer<BoundedString<64>> {
//!     r.at(note).title()
//! }
//! worth_program! {
//!     pub struct Notes;
//!     name: "notes.program",
//!     declare: [Note, WriteNote, NoteTitle],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
//! }
//! fn create_and_read(session: &Session<Notes>) -> Result<EntityRef<Note>, Error> {
//!     let title = BoundedString::new("hello")?;
//! let id = session.act(WriteNote { title })?;
//!     let _title = session.read(NoteTitle { note: id })?;
//!     Ok(id)
//! }
//! ```
#![forbid(unsafe_code)]

mod disclose;
mod history;
mod home;
mod live;
mod query;
mod read;
mod seams;
mod session;
mod write;

pub use disclose::DisclosedEntity;
#[doc(hidden)]
pub use read::FunctionRead;
#[doc(hidden)]
pub use write::Settable;

pub use history::{Bookmark, BookmarkOp, HistoryLine, HistoryStep, RedoKind, RedoOffer, RedoWire};
pub use home::{ApprovalProposal, ApprovalReadiness, GovernanceTx, Home, Precondition, Role};
pub use live::watch::{Live, Watch, WatchFrame, WatchRefusal};
pub use live::{
    Accepted, Aggregate, Changes, CommitWatch, DisplayChange, DisplayFrame, DisplayFrames,
    FieldPatch, Foldable, Frame, GroupDelta, LiveDelivery, LiveFold, LiveGroup, LivePage,
    LiveSettled, LiveStreamController, Offer, Pace, RelayedPage, RowDelta, SettledDelta,
};
pub use query::{Cursor, QueryPage, Ranked};
pub use read::{
    Answer, CacheDisposition, ChangeKind, ChildrenOf, CursorAt, CursorEntity, Disclose,
    DisplayQuestion, EdgeChange, Explained, FollowLineage, Followed, JobEnd, JobStanding,
    JobTicket, NeighborIds, OrderedChildren, Read, ReadHead, ReadRefusal, ReadSource, ReadStop,
    Reads, ReviewedHead, RowChange, SettledPage, Shown, Standing, StandingAnswer, Walk, WorldRead,
};
pub use session::{
    reveal_intent, Approval, BlobUpload, Conflict, ConflictReview, ConflictSeal, HistoryOperation,
    LandingOutcome, PinTarget, PlanInput, RefTransaction, Resolution, ReviewTarget, Session,
    SessionBranches, SessionHistory, SignedMergePlan, SignedMergePreparation, Stage,
    StagedSignedMerge,
};
pub use worth_query_decl::__macro::{
    host_action as action, host_admit as admit, host_producer as settle, host_question as question,
    host_transition as transition,
};
pub use worth_query_decl::read;
pub use write::{
    Asked, Batch, Delivery, Draft, EditStage, EditView, EphemeralAction, IdempotencyKey,
    InstalledAction, InstalledTransition, Plan, PreparedAction, Proposal, ProposedWorld,
    QueryCondition, Refused, ReplayReceipt, RetryPolicy, RowCursor, ScheduledAction,
    SuppliedQuestion, Tx, World, WorldDiff,
};

// Curated opaque error & runtime vocabulary (ZERO raw internal engine errors,
// ZERO setup/ops/replica/bridge types).
pub use worth_authz::{
    ApprovalDiscard, ApprovalFreshness, ApprovalSubject, DisclosedOptional as Disclosed,
    FreshAuthProof, Grant, GrantTarget, IntentDigest, PrincipalStatus,
};
pub use worth_exec::{
    CancellationToken, ChargedBytes, ExecutionBudget, ExecutionStop, Work, WorkLedger,
};
pub use worth_home::{
    timestamp_of, try_tick_of, BranchIntent, CommitNotice, Divergence, ExtraClauses, Occurrence,
    Receipt, TransactionKind,
};
pub use worth_id::{
    BranchId, CommitId, ErrorSpec as RefusalSpec, HomeId, RefusalKind, SchemaAspectId, Stamp,
};
pub use worth_merge::ApprovalDigest;
pub use worth_query_decl::lowering::EditVerb;
pub use worth_query_decl::lowering::{ComponentRef, GroupRef, OrderedProbe, SetProbe, Whole};
pub use worth_query_runtime::{
    CommitLogPage, CommitRecord, CursorRefusal, Demanded, Error, ErrorKind, FormulaFault,
    GateRefusal, Interruption, RecipeBinding, Violation, WriteReason, WriteViolation,
};
pub use worth_query_runtime::{SignedMergeReceipt, SignedMergeStatus};
pub use worth_relational::{
    grant_named, ApprovalOutcome, ApprovalProgress, BranchHead, ClassOwner, DependencyStep,
    DerivedChoice, DerivedReport, DurabilityPolicy, EdgeChangeKind, EffectRecord, EntityName,
    FieldSelection, ForkGrantCeiling, GateReadiness, LeaseGrant, NameSelection, Observed, OfEntity,
    OrderProblem, PageRoutes, PersistentName, ProducerDefect, Reach, ReadinessReason, RecipeStamp,
    RecordedRead, RecordedReads, Refusal, ResolutionSelection, ResolvedName, Side, SplitLabel,
    StagedBlobId, StalePlanReason, TraversalLimit, MAIN,
};
pub use worth_signal::{Tick, TickSpan};
pub use worth_store::BlobReader;
pub use worth_value::{KeyProvider, KeyVersion, KmsScope, RawBytes, RevealedSecret, Value};

pub use worth_query_decl::Made;
/// The usual signature of an installed action.
pub type Done<M = ()> = Result<M, Error>;

pub use worth_query_runtime::{Gap, PairQuery};
pub use worth_query_settle::UndecidedReason;
