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

/// How one operation that publishes a commit or moves a branch passes
/// through the lifecycle. Every field is a decision the table states.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitStageSpec {
    pub fence: Fence,
    pub principal: PrincipalPolicy,
    pub source_read: SourceRead,
    pub protection: ProtectionCheck,
}

/// How one home-scoped operation passes through the lifecycle.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HomeStageSpec {
    pub fence: Fence,
    pub principal: PrincipalPolicy,
    pub protection: ProtectionCheck,
}
