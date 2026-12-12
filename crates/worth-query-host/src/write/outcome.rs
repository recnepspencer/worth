//! How a call to the one write door may repeat ([`Run`]) and what it met
//! ([`Acted`]): a fresh run commits anew on every call; a keyed run
//! commits at most once per idempotency key and answers a retry from the
//! first run's receipt. Either may leave its outcome to recovery.

use worth_id::{BranchId, CommitId, CommitSeq, RecoveryEpoch, Stamp};
use worth_relational::{DerivedReport, EffectRecord, Receipt};
use worth_value::Timestamp;

use super::RunKey;
use crate::Error;

/// How a write through [`Session::act`](crate::Session::act) may repeat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Run {
    /// Commits anew on every call: a caller retrying a call whose outcome
    /// it never learned may commit twice. For callers that never retry,
    /// or whose writes are idempotent by construction.
    Fresh,
    /// Commits at most once per branch and `key`. A retry must match
    /// the principal, action, subject and `request` (the caller's digest
    /// of the inputs, including any reviewed basis).
    Keyed { key: RunKey, request: [u8; 32] },
}

/// What a landed write made.
#[derive(Clone, Debug)]
pub struct Committed {
    receipt: Receipt,
    stamp: Stamp,
    branch: BranchId,
    attempts: u8,
}

impl Committed {
    pub(crate) fn new(
        receipt: Receipt,
        epoch: RecoveryEpoch,
        branch: BranchId,
        attempts: u8,
    ) -> Self {
        // The issuing Store reserves one immutable epoch before its first
        // publication. Pair it with this receipt's LSN once, before returning.
        let stamp = if receipt.changed() {
            Stamp::new(epoch, CommitSeq::new(receipt.lsn()))
        } else {
            Stamp::ZERO
        };
        Self {
            receipt,
            stamp,
            branch,
            attempts,
        }
    }

    /// The commit; `None` when the write changed only home rows.
    pub fn commit(&self) -> Option<CommitId> {
        self.receipt.commit()
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// The original WAL stamp, identical to a keyed replay's. A fresh
    /// action that published nothing has [`Stamp::ZERO`].
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// The WAL position the commit was logged at.
    pub fn lsn(&self) -> u64 {
        self.receipt.lsn()
    }

    /// How many times the write ran: one when it landed on the head it
    /// began on or was rebased onto a moved head whose changes left every
    /// row it read alone; more when a commit moved a row it read first.
    pub fn attempts(&self) -> u8 {
        self.attempts
    }

    /// What settling the commit's derived values did: how many outputs
    /// (required producers, derived and formula fields) it evaluated, and
    /// how many came out unchanged and stopped there.
    pub fn derived(&self) -> DerivedReport {
        self.receipt.derived()
    }

    /// The ledger ids of the effects the commit sent.
    pub fn effects(&self) -> &[u64] {
        self.receipt.effects()
    }
}

/// What became of a write through the one door.
#[derive(Debug)]
pub enum Acted<R> {
    /// This call ran the write and committed it.
    Executed(R, Committed),
    /// An earlier keyed run of the same principal and request committed;
    /// its receipt row carries `stamp`. `effects` are the effects that
    /// run sent, each in its live ledger state.
    Replayed {
        stamp: Stamp,
        issued: Timestamp,
        effects: Vec<EffectRecord>,
    },
    /// A keyed run of the same key is executing now in this home.
    InFlight,
    /// The principal, action, subject or request differs from the original.
    Conflict,
    /// The commit reached the WAL but its outcome is left to recovery.
    Indeterminate(Error),
}

impl<R> Acted<R> {
    /// The write's answer and commit when this call ran it; an outcome
    /// left to recovery refuses with its cause, and any keyed outcome that
    /// ran nothing refuses as [`Error::NotExecuted`].
    pub fn executed(self) -> Result<(R, Committed), Error> {
        match self {
            Self::Executed(answer, committed) => Ok((answer, committed)),
            Self::Indeterminate(error) => Err(error),
            Self::Replayed { .. } => Err(Error::NotExecuted {
                outcome: "replayed",
            }),
            Self::InFlight => Err(Error::NotExecuted {
                outcome: "in flight",
            }),
            Self::Conflict => Err(Error::NotExecuted {
                outcome: "conflict",
            }),
        }
    }
}
