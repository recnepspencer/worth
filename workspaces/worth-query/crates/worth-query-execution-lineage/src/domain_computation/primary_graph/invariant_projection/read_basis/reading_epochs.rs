//! Settled first-parent touch epochs for addresses owned by reading memos.
use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

use worth_relational::facade::{
    history::{BranchId, CommitId, RelationalDescriptiveTouch},
    publication::{CommitTouchFeed, CommitTouchPublication},
};

use super::super::super::output_lineage::invalidation::{fact_key::FactPostingKey, touch_keys};
use super::CapturedReadFootprint;

type Listener = dyn Fn(CommitTouchPublication<'_>) + Send + Sync;

/// Publication can abandon observational currentness without refusing a writer.
const TOUCH_DELIVERY_LIMIT: usize = 1 << 16;

/// Keep sparse posting tables within the charged slot estimate after eviction.
const POSTING_CAPACITY_FACTOR: usize = 4;

#[derive(Default)]
pub(in crate::domain_computation::primary_graph) struct ReadingTouchEpochs {
    branches: Mutex<HashMap<BranchId, BranchEpoch>>,
    listener: OnceLock<Arc<Listener>>,
}

#[derive(Default)]
struct PostingEpoch {
    readers: usize,
    touched: u64,
}

struct BranchEpoch {
    head: Option<CommitId>,
    position: u64,
    uninterrupted: u64,
    complete_aggregates: u64,
    readers: usize,
    aggregate_readers: usize,
    postings: HashMap<FactPostingKey, PostingEpoch>,
}

struct EpochPublication<'a> {
    commit: CommitId,
    position: u64,
    first_parent: Option<CommitId>,
    touches: Option<&'a [RelationalDescriptiveTouch]>,
    aggregate_touches: Option<&'a [RelationalDescriptiveTouch]>,
}

impl<'a> From<CommitTouchPublication<'a>> for EpochPublication<'a> {
    fn from(publication: CommitTouchPublication<'a>) -> Self {
        Self {
            commit: publication.commit(),
            position: publication.position().0,
            first_parent: publication.first_parent(),
            touches: publication.touches(),
            aggregate_touches: publication.aggregate_touches(),
        }
    }
}

impl BranchEpoch {
    fn new(head: Option<CommitId>) -> Self {
        Self {
            head,
            position: 0,
            uninterrupted: 0,
            complete_aggregates: 0,
            readers: 0,
            aggregate_readers: 0,
            postings: HashMap::new(),
        }
    }

    fn observe(&mut self, publication: EpochPublication<'_>) {
        let position = publication.position;
        if position <= self.position {
            return;
        }
        let parent = self.head;
        let uninterrupted = self.uninterrupted;
        // Leave the epoch discontinuous until every available posting is
        // installed, even if the feed catches an observer panic.
        self.uninterrupted = position;
        self.head = Some(publication.commit);
        self.position = position;
        let exact = publication
            .touches
            .filter(|touches| touches.len() <= TOUCH_DELIVERY_LIMIT);
        let Some(touches) = exact.filter(|_| publication.first_parent == parent) else {
            return;
        };
        self.mark_touches(touches);
        if self.aggregate_readers != 0 {
            match publication
                .aggregate_touches
                .filter(|aggregates| aggregates.len() <= TOUCH_DELIVERY_LIMIT - touches.len())
            {
                Some(aggregates) => self.mark_touches(aggregates),
                None => self.complete_aggregates = position,
            }
        }
        self.uninterrupted = uninterrupted;
    }

    fn mark_touches(&mut self, touches: &[RelationalDescriptiveTouch]) {
        for touch in touches {
            let Ok(()) = touch_keys::visit(touch, |key| {
                if let Some(posting) = self.postings.get_mut(&key) {
                    posting.touched = self.position;
                }
                Ok::<(), Infallible>(())
            });
        }
    }
}

impl ReadingTouchEpochs {
    fn branches(&self) -> MutexGuard<'_, HashMap<BranchId, BranchEpoch>> {
        self.branches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(in crate::domain_computation::primary_graph) fn is_listening(&self) -> bool {
        self.listener.get().is_some()
    }

    pub(in crate::domain_computation::primary_graph) fn listen(
        self: &Arc<Self>,
        feed: CommitTouchFeed<'_>,
    ) {
        self.listener.get_or_init(|| {
            let receiver = Arc::downgrade(self);
            let listener: Arc<Listener> = Arc::new(move |publication| {
                if let Some(receiver) = receiver.upgrade()
                    && let Some(branch) = receiver.branches().get_mut(publication.branch())
                {
                    branch.observe(publication.into());
                }
            });
            feed.listen(&listener);
            listener
        });
    }

    /// Enroll the addresses while the initial basis and the feed agree.
    /// At a historical basis, or while settlement delivery is pending, the
    /// exact-basis memo is still available.
    pub(in crate::domain_computation::primary_graph) fn retain(
        self: &Arc<Self>,
        branch: BranchId,
        basis: Option<CommitId>,
        footprint: CapturedReadFootprint,
    ) -> Option<ReadingTouchEpoch> {
        let mut branches = self.branches();
        let tracked = branches
            .entry(branch.clone())
            .or_insert_with(|| BranchEpoch::new(basis));
        if tracked.head != basis {
            return None;
        }
        for address in footprint.addresses() {
            tracked.postings.entry(address.clone()).or_default().readers += 1;
        }
        tracked.readers += 1;
        tracked.aggregate_readers += usize::from(footprint.requires_aggregate_touches());
        Some(ReadingTouchEpoch {
            owner: Arc::clone(self),
            branch,
            observed: tracked.position,
            footprint,
        })
    }
}

/// A byte-budgeted cache slot owns its dependency postings until eviction.
pub(in crate::domain_computation::primary_graph) struct ReadingTouchEpoch {
    owner: Arc<ReadingTouchEpochs>,
    branch: BranchId,
    observed: u64,
    footprint: CapturedReadFootprint,
}

impl ReadingTouchEpoch {
    pub(in crate::domain_computation::primary_graph) fn retained_bytes(
        branch: &BranchId,
        footprint: &CapturedReadFootprint,
    ) -> usize {
        // Charge each slot for the shared branch, its cloned addresses and
        // their postings. The footprint's owned allocation is charged too.
        worth_foundational::allocation_layout::vec_bytes::<(BranchId, BranchEpoch)>(
            POSTING_CAPACITY_FACTOR,
        )
        .expect("branch epoch layout")
        .saturating_add(branch.owned_retained_bytes().saturating_mul(2))
        .saturating_add(footprint.retained_address_bytes())
        .saturating_add(
            footprint
                .addresses()
                .iter()
                .fold(0_usize, |bytes, address| {
                    bytes.saturating_add(address.owned_retained_bytes())
                }),
        )
        .saturating_add(
            worth_foundational::allocation_layout::vec_bytes::<(FactPostingKey, PostingEpoch)>(
                footprint
                    .addresses()
                    .len()
                    .saturating_mul(POSTING_CAPACITY_FACTOR),
            )
            .unwrap_or(usize::MAX),
        )
    }

    /// Expected O(addresses), independent of the distance between commits.
    pub(in crate::domain_computation::primary_graph) fn holds_at(
        &self,
        basis: Option<CommitId>,
    ) -> bool {
        let branches = self.owner.branches();
        let branch = &branches[&self.branch];
        branch.head == basis
            && branch.uninterrupted <= self.observed
            && (!self.footprint.requires_aggregate_touches()
                || branch.complete_aggregates <= self.observed)
            && self
                .footprint
                .addresses()
                .iter()
                .all(|address| branch.postings[address].touched <= self.observed)
    }
}

impl Drop for ReadingTouchEpoch {
    fn drop(&mut self) {
        let mut branches = self.owner.branches();
        let branch = branches
            .get_mut(&self.branch)
            .expect("a live epoch owns its branch");
        branch.readers -= 1;
        if branch.readers == 0 {
            branches.remove(&self.branch);
            if branches.capacity() > branches.len().saturating_mul(POSTING_CAPACITY_FACTOR) {
                let target = branches.len().saturating_mul(2);
                branches.shrink_to(target);
            }
            return;
        }
        branch.aggregate_readers -= usize::from(self.footprint.requires_aggregate_touches());
        for address in self.footprint.addresses() {
            let posting = branch
                .postings
                .get_mut(address)
                .expect("a live epoch owns its postings");
            posting.readers -= 1;
            if posting.readers == 0 {
                branch.postings.remove(address);
            }
        }
        if branch.postings.capacity()
            > branch
                .postings
                .len()
                .saturating_mul(POSTING_CAPACITY_FACTOR)
        {
            branch
                .postings
                .shrink_to(branch.postings.len().saturating_mul(2));
        }
    }
}

#[cfg(test)]
mod conformance;
