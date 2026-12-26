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
    pub fn protection(self) -> BranchProtection {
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
    // Two copies of a home can fork the same branch number at the same
    // commit. A speculative copy must never satisfy a durable review.
    speculative: bool,
}

impl ExpectedHeadToken {
    pub fn head(&self) -> CommitId {
        self.head
    }

    pub fn movement_generation(&self) -> u64 {
        self.movement_generation
    }
}

/// Fixed at creation. Only genesis owns production custody.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Execution {
    Live,
    Feature,
    Inert,
}

impl Execution {
    pub fn checked(id: BranchId, live: bool) -> Result<Self, crate::Error> {
        if live && id.get() != 0 {
            return Ok(Self::Feature);
        }
        if !live && id.get() == 0 {
            return Err(crate::Error::Corrupt("branch execution class"));
        }
        Ok(if live { Self::Live } else { Self::Inert })
    }
}

/// One branch's reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct BranchRef {
    pub id: BranchId,
    pub execution: Execution,
    pub incarnation: HomeIncarnation,
    pub movement_generation: u64,
    pub head: CommitId,
    pub sharing: Sharing,
    pub durability: DurabilityPolicy,
    pub redo_tip: Option<CommitId>,
    /// The undo group new commits join (0: each commit is its own group).
    pub undo_group: u64,
    /// The branch clock: the stamp of this branch's newest row.
    pub clock: u64,
    /// How many times the head moved backwards or sideways (undo, redo).
    pub rewinds: u64,
    /// Durable undo and redo count. Fast-forward preserves ancestry and
    /// keeps pending effects current even though it invalidates row reads.
    pub undo_rewinds: u64,
    /// The gesture branch open on this branch, if any.
    pub gesture: Option<BranchId>,
    /// The branch this gesture branch will be adopted into.
    pub gesture_of: Option<BranchId>,
    /// Whether a bookmark holds its history here. Fixed at creation: a
    /// pinned head never moves, so what it names stays what was marked.
    pub pinned: bool,
    /// The rule set the branch's rows are known to keep: its head
    /// commit's, or the program's after a checked fast-forward.
    pub reconciled: InvariantSetDigest,
}

impl BranchRef {
    /// Production and explicitly authorized feature forks can dispatch effects.
    pub fn dispatches(&self) -> bool {
        self.execution != Execution::Inert
    }

    /// Only the production reference owns secret custody and schedules.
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

    /// Whether this reference itself is a gesture over another branch.
    pub fn is_gesture(&self) -> bool {
        self.gesture_of.is_some()
    }

    /// A head whose changes can be discarded without a durable landing.
    pub fn is_speculative(&self) -> bool {
        self.durability == DurabilityPolicy::MemoryOnly || self.is_gesture()
    }

    /// The rule set this branch's rows are known to keep. An undo, redo or
    /// checkout restores the stamp of the commit it moves to.
    pub fn reconciled_invariants(&self) -> InvariantSetDigest {
        self.reconciled
    }

    /// The token expecting this reference's head in `home`.
    pub fn token(&self, home: HomeId) -> ExpectedHeadToken {
        ExpectedHeadToken {
            home,
            branch: self.id,
            head: self.head,
            movement_generation: self.movement_generation,
            speculative: self.is_speculative(),
        }
    }
}
