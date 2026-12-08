//! The persistent tree and the indexes built on it, through the public API.
mod suite {
    mod edit_batch;
    mod intervals;
    mod oracle;
    mod postings;
    mod spatial;
}

use worth_id::{CommitSeq, RecoveryEpoch, Stamp};

pub fn stamp(seq: u64) -> Stamp {
    Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(seq))
}

/// A small deterministic generator, so sized tests need no seed plumbing.
pub struct Seed(pub u64);

impl Seed {
    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}
