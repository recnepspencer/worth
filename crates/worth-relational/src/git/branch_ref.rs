//! A branch reference: where a branch's head is, how it moved, how durable
//! its commits must be, and what undo can bring back.

use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId, HomeId, HomeIncarnation};

use crate::schema::InvariantSetDigest;

/// Who may move a branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sharing {
    /// One author's working branch.
    Private,
    /// Shared with others; governed by its write protection.
    Shared(BranchProtection),
}

impl Sharing {
    /// The protection this sharing stands for when the branch has no
    /// protection row of its own: a private branch is open.
    pub(crate) fn protection(self) -> BranchProtection {
        match self {
            Self::Private => BranchProtection::open(),
            Self::Shared(protection) => protection,
        }
    }
}

/// How durable a branch's commits are before they are acknowledged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DurabilityPolicy {
    /// Logged without a sync; durable with the next stronger commit or
    /// checkpoint. A crash may leave a speculative fork behind, but
    /// reopening always discards gestures owned by the previous process.
    /// Clean close discards unprotected memory-only branches.
    MemoryOnly,
    /// Synced to survive power loss before the commit returns.
    PowerLossDurable,
}

/// The fence a caller presents to say which head it expects, bound to the
/// home that issued it: a token from another home never matches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExpectedHeadToken {
    pub(crate) home: HomeId,
    pub(crate) branch: BranchId,
    pub(crate) head: CommitId,
    pub(crate) movement_generation: u64,
}

impl ExpectedHeadToken {
    pub fn head(&self) -> CommitId {
        self.head
    }

    pub fn movement_generation(&self) -> u64 {
        self.movement_generation
    }
}

/// Fixed at creation. Only genesis is live.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Execution {
    Live,
    Inert,
}

impl Execution {
    pub(crate) fn checked(id: BranchId, live: bool) -> Result<Self, crate::Error> {
        if live != (id.get() == 0) {
            return Err(crate::Error::Corrupt("branch execution class"));
        }
        Ok(if live { Self::Live } else { Self::Inert })
    }
}

/// One branch's reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BranchRef {
    pub(crate) id: BranchId,
    /// Incomplete until the one revert advances this reference. Its head
    /// then permanently names that proposal, even after consumption.
    pub(crate) rollback: Option<super::Rollback>,
    pub(crate) execution: Execution,
    pub(crate) incarnation: HomeIncarnation,
    pub(crate) movement_generation: u64,
    pub(crate) head: CommitId,
    pub(crate) sharing: Sharing,
    pub(crate) durability: DurabilityPolicy,
    pub(crate) redo_tip: Option<CommitId>,
    /// The undo group new commits join (0: each commit is its own group).
    pub(crate) undo_group: u64,
    /// The branch clock: the stamp of this branch's newest row.
    pub(crate) clock: u64,
    /// How many times the head moved backwards or sideways (undo, redo).
    pub(crate) rewinds: u64,
    /// The gesture branch open on this branch, if any.
    pub(crate) gesture: Option<BranchId>,
    /// The branch this gesture branch will be adopted into.
    pub(crate) gesture_of: Option<BranchId>,
    /// The rule set the branch's rows are known to keep: its head
    /// commit's, or the program's after a checked fast-forward.
    pub(crate) reconciled: InvariantSetDigest,
}

impl BranchRef {
    /// Only the production reference can execute external work.
    pub fn is_live(&self) -> bool {
        self.execution == Execution::Live
    }

    pub fn id(&self) -> BranchId {
        self.id
    }

    pub fn incarnation(&self) -> HomeIncarnation {
        self.incarnation
    }

    pub fn movement_generation(&self) -> u64 {
        self.movement_generation
    }

    pub fn head(&self) -> CommitId {
        self.head
    }

    pub fn sharing(&self) -> Sharing {
        self.sharing
    }

    pub fn durability(&self) -> DurabilityPolicy {
        self.durability
    }

    pub fn redo_tip(&self) -> Option<CommitId> {
        self.redo_tip
    }

    pub fn undo_group(&self) -> u64 {
        self.undo_group
    }

    pub fn gesture(&self) -> Option<BranchId> {
        self.gesture
    }

    /// The rule set this branch's rows are known to keep. An undo, redo or
    /// checkout restores the stamp of the commit it moves to.
    pub fn reconciled_invariants(&self) -> InvariantSetDigest {
        self.reconciled
    }

    /// The token expecting this reference's head in `home`.
    pub(crate) fn token(&self, home: HomeId) -> ExpectedHeadToken {
        ExpectedHeadToken {
            home,
            branch: self.id,
            head: self.head,
            movement_generation: self.movement_generation,
        }
    }
}
