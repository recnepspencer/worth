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

/// A branch position for history, conditional deletion and publication.
/// A wire position carries no proof that a principal saw this revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BranchHead {
    pub(crate) home: HomeId,
    pub(crate) branch: BranchId,
    pub(crate) head: CommitId,
    pub(crate) movement_generation: u64,
    // Two copies of a home can fork the same branch number at the same
    // commit. A speculative copy must never satisfy a durable review.
    speculative: bool,
}

impl BranchHead {
    /// Bind a reviewed request to the exact position, including speculative
    /// status, even when a later undo returns to the same commit.
    pub fn bind_request(&self, request: [u8; 32]) -> [u8; 32] {
        worth_id::Derivation::new(worth_id::Domain::KeyedReceipt)
            .framed(b"reviewed-write/v1")
            .fixed(&request)
            .fixed(&self.home.to_bytes())
            .u64(self.branch.get())
            .fixed(&self.head.to_bytes())
            .u64(self.movement_generation)
            .fixed(&[u8::from(self.speculative)])
            .finish()
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    pub fn same_home(&self, other: &Self) -> bool {
        self.home == other.home
    }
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
    /// Process-local undo and redo count for volatile observations.
    /// A fast-forward counts as a rewind but not here.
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
    pub fn token(&self, home: HomeId) -> BranchHead {
        BranchHead {
            home,
            branch: self.id,
            head: self.head,
            movement_generation: self.movement_generation,
            speculative: self.is_speculative(),
        }
    }
}

/// Format version, home, branch, commit and movement generation, in that order.
pub const HEAD_WIRE_BYTES: usize = 1 + 16 + 8 + 32 + 8;
const VERSION: u8 = 1;

/// A durable head precondition. Decoding grants no authority to read or move it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeadWire([u8; HEAD_WIRE_BYTES]);

impl BranchHead {
    /// Speculative heads cannot be carried across processes.
    pub fn to_wire(&self) -> Result<HeadWire, crate::Error> {
        if self.speculative {
            return Err(worth_value::Error::OutOfRange {
                what: "speculative head on a durable wire",
            }
            .into());
        }
        let mut bytes = [0; HEAD_WIRE_BYTES];
        let (version, rest) = bytes.split_at_mut(1);
        let (home, rest) = rest.split_at_mut(16);
        let (branch, rest) = rest.split_at_mut(8);
        let (head, generation) = rest.split_at_mut(32);
        version.copy_from_slice(&[VERSION]);
        home.copy_from_slice(&self.home.to_bytes());
        branch.copy_from_slice(&self.branch.get().to_be_bytes());
        head.copy_from_slice(&self.head.to_bytes());
        generation.copy_from_slice(&self.movement_generation.to_be_bytes());
        Ok(HeadWire(bytes))
    }

    pub fn from_wire(HeadWire(bytes): HeadWire) -> Self {
        fn fixed<const N: usize>(bytes: &[u8]) -> [u8; N] {
            let mut field = [0; N];
            field.copy_from_slice(bytes);
            field
        }
        let (_, rest) = bytes.split_at(1);
        let (home, rest) = rest.split_at(16);
        let (branch, rest) = rest.split_at(8);
        let (head, generation) = rest.split_at(32);
        Self {
            home: HomeId::from_bytes(fixed(home)),
            branch: BranchId::new(u64::from_be_bytes(fixed(branch))),
            head: CommitId::from_bytes(fixed(head)),
            movement_generation: u64::from_be_bytes(fixed(generation)),
            speculative: false,
        }
    }
}

impl std::fmt::Display for HeadWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl std::str::FromStr for HeadWire {
    type Err = crate::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || worth_value::Error::OutOfRange {
            what: "durable head wire",
        };
        if text.len() != HEAD_WIRE_BYTES * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid().into());
        }
        let mut bytes = [0; HEAD_WIRE_BYTES];
        for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
            let hex = std::str::from_utf8(pair).map_err(|_| invalid())?;
            *byte = u8::from_str_radix(hex, 16).map_err(|_| invalid())?;
        }
        if bytes.first() != Some(&VERSION) {
            return Err(invalid().into());
        }
        Ok(Self(bytes))
    }
}
