//! The userland runtime front door of WORTH: [`Home`], [`Session`],
//! [`PinnedSnapshot`], [`Draft`], [`WorkspaceGesture`], branches, merges,
//! history trees, keyset-paged queries, live queries, managed compute, and
//! the opaque 8-byte [`Error`].
//!
//! Opening and configuring homes lives in `worth-query-open`; operator
//! workers, schedules, backup/archive, maintenance, diagnostics, and read
//! replicas live in `worth-query-ops`.
//!
//! ```
//! use worth_query_decl::{
//!     worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
//!     WorthEntity,
//! };
//! use worth_query_host::{Acted, Error, Run, Session, SnapshotRead};
//! #[derive(WorthEntity)]
//! #[worth(name = "notes.note")]
//! pub struct Note {
//!     pub title: BoundedString<64>,
//! }
//! #[derive(WorthAction)]
//! #[worth(name = "notes.write", writes(Note))]
//! pub struct WriteNote {
//!     pub title: BoundedString<64>,
//! }
//! worth_program! {
//!     pub struct Notes;
//!     name: "notes.program",
//!     entities: [Note],
//!     actions: [WriteNote],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
//! }
//! fn create_and_read(session: &Session<Notes>) -> Result<EntityRef<Note>, Error> {
//!     let title = BoundedString::new("hello")?;
//!     let acted: Acted<EntityRef<Note>> = session.act(
//!         Run::fresh(session.principal(), WriteNote { title }),
//!         |draft, input| draft.insert(Note { title: input.title.clone() }),
//!     )?;
//!     let (id, _receipt) = acted.executed()?;
//!     let _row = session.pin()?.row(id)?;
//!     Ok(id)
//! }
//! ```
#![forbid(unsafe_code)]

mod compute;
mod disclose;
mod gesture;
mod history;
mod home;
mod live;
mod query;
mod read;
mod seams;
mod session;
mod write;

pub use compute::ManagedComputeJob;
pub use disclose::DisclosedEntity;
pub use gesture::WorkspaceGesture;
pub use history::{Bookmark, HistoryLine, HistoryStep, RedoKind, RedoOffer, RedoWire};
pub use home::{GovernanceTx, Home, ProtectedBranch};
pub use live::{
    Accepted, Aggregate, Changes, CommitWatch, DisplayChange, DisplayFrame, DisplayStep,
    FieldPatch, Foldable, Folded, Frame, GroupBy, GroupDelta, GroupFrame, Grouped, Live,
    LiveDelivery, LiveDisplay, LiveFold, LiveSettled, LiveStats, LiveStreamController, Offer, Pace,
    PageFrame, Paged, RelayedPage, RowDelta, SettledDelta, Unfolded,
};
pub use query::{Cursor, QueryPage, QueryPlan, Ranked};
pub use read::{
    BrokenPick, ChangeKind, Confined, CurrentAnswer, DisplayProducer, DisplayQuestion, EdgeChange,
    Gap, Incomplete, JobContext, JobEnd, JobStanding, JobTicket, MemoWriter, NeighborBatch, Picked,
    PinnedSnapshot, PreviewSnapshot, RetiredAnswer, ReviewedHead, RowChange, SettledPage,
    SettledView, Shown, SnapshotRead, Standing, Walk, WalkRelation,
};
pub use session::{
    reveal_intent, Approval, CherryPickReview, CommitLogPage, CommitRecord, DerivedConflict,
    FieldConflict, InspectedCherryPick, InspectedRevert, LandedEdge, LandedRow, LandingOutcome,
    LifecycleConflict, LiveId, MergeConflict, MergeReview, RefTransaction, Reopened, RevertReview,
    RevertSide, Session, SessionBranches, SignedMergePlan, SignedMergePreparation,
    SignedMergeReceipt, SignedMergeStatus, StagedSignedMerge, TagChange,
};
pub use write::{
    action_intent, Acted, ActionPlan, Asked, Committed, Draft, EditStage, EditView,
    PreparedPreview, Run, RunKey, SignedTotal, StagedPreview,
};

// Curated opaque error & runtime vocabulary (ZERO raw internal engine errors,
// ZERO setup/ops/replica/bridge types).
pub use worth_authz::{
    ApprovalDiscard, FreshAuthProof, Grant, GrantTarget, IntentDigest, PrincipalStatus,
};
pub use worth_exec::{
    CancellationSource, CancellationToken, ChargedBytes, ExecutionBudget, ExecutionStop, Loan,
    Reading as MeterReading, Usage, Work, WorkLedger,
};
pub use worth_home::{
    timestamp_of, try_tick_of, ApprovalProposal, ApprovalReadiness, BlobUpload, BranchIntent,
    CommitNotice, Divergence, ExtraClauses, Receipt, RecordKey, RecordPage, TransactionKind,
};
pub use worth_id::{BranchId, CommitId, ErrorSpec as RefusalSpec, HomeId, RefusalKind, Stamp};
pub use worth_merge::ApprovalDigest;
pub use worth_query_runtime::{
    CaseOutput, CursorRefusal, Demanded, DisclosureFingerprint, Error, ErrorKind, FormulaFault,
    GateRefusal, Interruption, ObservedValue, ReportStatus, Violation,
};
pub use worth_query_settle::UndecidedReason;
pub use worth_relational::{
    grant_named, ApprovalOutcome, ApprovalProgress, Birth, BranchHead, ClassOwner, ConflictKind,
    DerivedChoice, DerivedReport, DurabilityPolicy, EdgeChangeKind, EffectRecord, EntityLineage,
    EntityName, ExpectedSharingToken, ForkGrantCeiling, GateReadiness, LeaseGrant, NameSelection,
    OfEntity, PersistentName, ProducerDefect, ReadinessReason, Refusal, ResolvedName, Sharing,
    Side, SplitLabel, StagedBlobId, TraversalLimit, WalkLimit, MAIN,
};
pub use worth_signal::{DeliveryCursor, Tick, TickSpan};
pub use worth_store::BlobReader;
pub use worth_value::{KeyProvider, KeyVersion, KmsScope, RawBytes, RevealedSecret};
