//! The unpublished root steps and their exact resident byte charge.
use std::collections::VecDeque;

use super::{CommittedRootDelta, StagedCandidateFrame};

#[derive(Default)]
pub(in super::super) struct CommittedOverlay {
    pending: VecDeque<CommittedRootDelta>,
    pending_bytes: u64,
    taken_bytes: u64,
    taken_deltas: usize,
}

impl CommittedOverlay {
    pub(super) fn push(&mut self, delta: CommittedRootDelta) {
        let bytes = delta
            .frames
            .iter()
            .map(StagedCandidateFrame::byte_count)
            .sum::<u64>();
        self.pending.push_back(delta);
        self.pending_bytes += bytes;
    }

    pub(super) fn pending_front(&self) -> Option<&CommittedRootDelta> {
        self.pending.front()
    }

    pub(super) fn pending_is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub(super) fn has_backlog(&self) -> bool {
        !self.pending_is_empty() || self.taken_bytes != 0
    }

    /// Deltas not yet on media: those waiting and those a publication took.
    pub(in super::super) fn unpublished_deltas(&self) -> usize {
        self.pending.len() + self.taken_deltas
    }

    pub(super) fn resident_bytes(&self) -> u64 {
        self.pending_bytes + self.taken_bytes
    }

    /// The publication serial allows just one taken prefix.
    pub(super) fn take(&mut self) -> VecDeque<CommittedRootDelta> {
        self.taken_bytes = std::mem::take(&mut self.pending_bytes);
        self.taken_deltas = self.pending.len();
        std::mem::take(&mut self.pending)
    }

    /// Reinstalls the entire taken prefix, ahead of any later installations.
    pub(super) fn restore(&mut self, mut prefix: VecDeque<CommittedRootDelta>) {
        prefix.append(&mut self.pending);
        self.pending = prefix;
        self.pending_bytes += std::mem::take(&mut self.taken_bytes);
        self.taken_deltas = 0;
    }

    pub(super) fn finish_take(&mut self) {
        self.taken_bytes = 0;
        self.taken_deltas = 0;
    }
}

#[cfg(test)]
const _: () = {
    trait RequiresUniqueOwner<Marker> {
        const WITNESS: () = ();
    }
    impl<T> RequiresUniqueOwner<()> for T {}
    struct Cloneable;
    impl<T: Clone> RequiresUniqueOwner<Cloneable> for T {}
    let () = <CommittedOverlay as RequiresUniqueOwner<_>>::WITNESS;
    <super::PhysicalCurrentRootState as RequiresUniqueOwner<_>>::WITNESS
};
