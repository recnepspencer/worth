//! Commit stamps and incarnation fences.

use crate::{Error, HomeId};

/// The recovery epoch; recovery durably reserves `epoch + 1` before it
/// truncates a WAL tail, so no stamp is ever issued twice.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RecoveryEpoch(u32);

impl RecoveryEpoch {
    pub const FIRST: Self = Self(0);

    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    pub fn next(self) -> Result<Self, Error> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(Error::CounterExhausted)
    }
}

/// A commit sequence number within one recovery epoch.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CommitSeq(u64);

impl CommitSeq {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// `(RecoveryEpoch, CommitSeq)`, ordered lexicographically.
///
/// Every cell, aspect and memo carries one; a later epoch dominates every
/// sequence number of an earlier one.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Stamp {
    epoch: u32,
    seq: u64,
}

impl Stamp {
    pub const ZERO: Self = Self { epoch: 0, seq: 0 };

    pub const fn new(epoch: RecoveryEpoch, seq: CommitSeq) -> Self {
        Self {
            epoch: epoch.0,
            seq: seq.0,
        }
    }

    pub const fn epoch(self) -> RecoveryEpoch {
        RecoveryEpoch(self.epoch)
    }

    pub const fn seq(self) -> CommitSeq {
        CommitSeq(self.seq)
    }

    /// The next commit in the same epoch.
    pub fn next_commit(self) -> Result<Self, Error> {
        let seq = self.seq.checked_add(1).ok_or(Error::CounterExhausted)?;
        Ok(Self { seq, ..self })
    }

    /// The first stamp of the epoch after this one.
    pub fn first_of_next_epoch(self) -> Result<Self, Error> {
        let epoch = self.epoch.checked_add(1).ok_or(Error::CounterExhausted)?;
        Ok(Self { epoch, seq: 0 })
    }
}

/// How many times a home has been opened by a writer.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HomeIncarnation(u64);

impl HomeIncarnation {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Binds work to one incarnation of one home.
///
/// A worker from a dead process presents its old fence and is refused, so a
/// late completion can never settle state owned by the new incarnation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HomeIncarnationFence {
    home: HomeId,
    incarnation: HomeIncarnation,
}

impl HomeIncarnationFence {
    pub const fn new(home: HomeId, incarnation: HomeIncarnation) -> Self {
        Self { home, incarnation }
    }

    pub const fn home(self) -> HomeId {
        self.home
    }

    pub const fn incarnation(self) -> HomeIncarnation {
        self.incarnation
    }

    /// The fence of the next writer to open this home.
    pub fn successor(self) -> Result<Self, Error> {
        let next = self
            .incarnation
            .0
            .checked_add(1)
            .ok_or(Error::CounterExhausted)?;
        Ok(Self {
            incarnation: HomeIncarnation(next),
            ..self
        })
    }

    /// Admits `presented` only if it is exactly this fence.
    pub fn admit(self, presented: Self) -> Result<(), Error> {
        if presented.home != self.home {
            return Err(Error::ForeignHome {
                expected: self.home,
                presented: presented.home,
            });
        }
        if presented.incarnation != self.incarnation {
            return Err(Error::StaleIncarnation {
                current: self.incarnation,
                presented: presented.incarnation,
            });
        }
        Ok(())
    }
}
