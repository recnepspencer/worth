//! The columns of the lifecycle tables: each a named enum, so a stage spec
//! states every decision and a new decision is a compile error at every
//! table row.

/// Which home states admit an operation, and where the close fence is
/// checked for it. [`Fence::admits`] is the one table deciding it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fence {
    /// Counts a session first, then publishes under the writer lock:
    /// admitted only while the home is open.
    SessionThenPublication,
    /// Publishes one root delta under the writer lock: admitted only while
    /// the home is open.
    Publication,
    /// Checks the fence on entry (before any provider is asked or anything
    /// is built), then publishes: admitted only while the home is open.
    EntryThenPublication,
    /// Admits a counted holder (a snapshot, a subscription, a blob lease, a
    /// previewing session) that publishes nothing: only while open.
    HolderEntry,
    /// Releases a holder a closing home waits for: admitted while it
    /// drains, refused once it is sealed.
    Drain,
    /// Takes the writer lock without publishing: admitted in every state.
    WriterOnly,
    /// The close itself, which resumes from whatever state it finds.
    CloseItself,
}

/// Whose rights decide whether an operation may run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrincipalPolicy {
    /// The caller of the home is trusted; no principal is consulted.
    Trusted,
    /// The bound actor's ReBAC rights admit the writes at commit; with no
    /// actor bound, the commit is trusted.
    ActorIfPresent,
    /// The ReBAC merge gate decides for the merging actor (and approver).
    MergeGate,
    /// The principal must hold a capability declared on the branch.
    BranchCapability,
    /// The approving principal must be active, hold approve on the target
    /// and read every row the approved plan touches.
    Approver,
}

/// Which part of the moved branch's policy decides an operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolicyCheck {
    /// No policy applies: the operation moves no ref.
    None,
    /// Every gate of the target's policy, over the sealed commit's tracked
    /// draft; a gate the mover may bypass is recorded on the commit.
    GatesAtSeal,
    /// Every gate at seal for a merge commit, or under the writer lock for
    /// a fast-forward (which records no bypass); and the quorum of every
    /// approval rule the merge triggers.
    GatesAndQuorum,
    /// Every gate over the head the ref moves to, under the writer lock,
    /// with no bypass: the move makes no commit to record one on.
    GatesUnderLock,
}

/// Whether replaying a change from another branch requires the right to
/// read that branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceRead {
    /// The operation reads no other branch.
    NotApplicable,
    /// Read on the source branch is required whenever a principal is bound:
    /// the merge gate decides it for a merging actor, and a principal-bound
    /// replay's admission (`GatePass::clear_source_read`) for its actor,
    /// from facts read in the replay's own transaction.
    WhenPrincipalBound,
}

/// Which branch-protection flags may refuse an operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtectionCheck {
    /// No protection flag applies.
    None,
    /// `forbid_direct_writes` refuses an actor's commit (decided by the
    /// commit's write authorization; a trusted commit binds no actor).
    DirectWriteWithActor,
    /// `forbid_merge_into` on the target and `forbid_merge_as_source` on
    /// the source (decided by the merge gate).
    MergeIntoAndSource,
    /// `forbid_delete` refuses deleting the branch.
    Delete,
    /// `forbid_branch_from` refuses forking the branch.
    BranchFrom,
}

/// What must hold of the branch an operation acts on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchPrecondition {
    /// The operation acts on no branch.
    None,
    /// The branch exists.
    Exists,
    /// The branch head is still exactly the one the caller expected.
    HeadAtExpected,
    /// The target head is still the one the merge plan was made against.
    HeadAtPlan,
    /// The branch has an undo group to rewind.
    HasUndo,
    /// The branch has an undone group to replay.
    HasRedo,
    /// The branch has no gesture open over it.
    NoOpenGesture,
    /// The branch is an open gesture.
    IsGesture,
    /// The branch is not `MAIN` and has no gesture open over it.
    DeletableNotMain,
}

/// What a successful operation publishes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Publication {
    /// Nothing: a holder, a preview or a report.
    Nothing,
    /// One commit on the branch.
    Commit,
    /// Nothing when up to date, a fast-forward, or a merge commit.
    CommitOrFastForward,
    /// The branch head moves to a commit it already has in its history.
    BranchMove,
    /// A new branch.
    Fork,
    /// The branch ref goes away.
    BranchDelete,
    /// The branch's sharing and its protection row.
    Sharing,
    /// Home rows only (tags, memo entries, the effect ledger, receipts).
    HomeRows,
    /// The store's checkpoint.
    Checkpoint,
    /// The ref of each memory-only branch whose protection allows deleting
    /// it goes away, each in a delta of its own; then the store's
    /// checkpoint.
    DiscardsThenCheckpoint,
    /// A new incarnation of the home.
    Incarnation,
    /// A new home seeded from this one; this home is unchanged.
    Environment,
}

/// What a concurrent change can refuse the operation with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConflictSurface {
    /// Nothing concurrent can refuse it.
    None,
    /// The fence revalidates every read and rebases the delta.
    ReadSet,
    /// Read-set revalidation, with any head movement also refusing a
    /// transaction fenced by [`Tx::expect_head`](crate::Tx::expect_head).
    ReadSetOrExpectedHead,
    /// Three-way conflicts refuse it, then the fence revalidates the reads.
    ThreeWayThenReadSet,
    /// Any movement of the branch head refuses it.
    ExpectedHead,
    /// Conflicts, a changed plan or a moved target refuse it.
    MergePlan,
    /// Decided against the newest root under the writer lock.
    NewestRoot,
}

/// How one operation that publishes a commit or moves a branch passes
/// through the lifecycle. Every field is a decision the table states.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitStageSpec {
    pub fence: Fence,
    pub principal: PrincipalPolicy,
    pub source_read: SourceRead,
    pub protection: ProtectionCheck,
    pub branch: BranchPrecondition,
    pub publishes: Publication,
    pub conflict: ConflictSurface,
    pub policy: PolicyCheck,
}

/// How one home-scoped operation passes through the lifecycle.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HomeStageSpec {
    pub fence: Fence,
    pub principal: PrincipalPolicy,
    pub protection: ProtectionCheck,
    pub branch: BranchPrecondition,
    pub publishes: Publication,
    pub conflict: ConflictSurface,
}
