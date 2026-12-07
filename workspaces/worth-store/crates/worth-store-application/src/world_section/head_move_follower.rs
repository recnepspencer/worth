//! An admitted head move's reachability entry commits in its World record's
//! WAL member, or the record does not publish.
use super::ApplicationWorldMedium;
use crate::registry::GLOBAL_REACHABILITY_JOURNAL;
use std::sync::Arc;
use worth_foundational::facade::WorldDurableJournal;
use worth_runtime_world::facade::{
    HeadMoveFollowerScope, WorldHeadMoveFate, WorldHeadMoveFollower,
};
use worth_store::physical_runtime::{
    OrderedJournalFollower, OrderedJournalFollowerFate, OrderedJournalFollowerRefusal,
    OrderedJournalLead,
};
use worth_store_ordered_journal::facade::OrderedJournalName;

/// Offers `follower` as the mandatory follower of this thread's next record
/// on `journal`. `None` when the Home is no longer serving.
pub(super) fn scope(
    medium: &ApplicationWorldMedium,
    journal: WorldDurableJournal,
    follower: Arc<dyn WorldHeadMoveFollower>,
) -> Option<HeadMoveFollowerScope> {
    let serving = medium.serving().ok()?;
    let lead = OrderedJournalName::new(journal.name()).ok()?;
    let scope = serving.scope_journal_follower(lead, Arc::new(MandatoryHeadMove(follower)));
    Some(HeadMoveFollowerScope::new(move || drop(scope)))
}

/// The entry a head move contributes to a member another follower frames.
pub(super) fn entry(follower: &dyn WorldHeadMoveFollower) -> (OrderedJournalName, Vec<u8>) {
    (reachability_journal(), follower.entry())
}

/// The head move's fate is the member's fate.
pub(super) fn fate(fate: &OrderedJournalFollowerFate) -> WorldHeadMoveFate {
    match fate {
        OrderedJournalFollowerFate::Committed(_) => WorldHeadMoveFate::Published,
        OrderedJournalFollowerFate::Declined | OrderedJournalFollowerFate::ProvenNoEffect => {
            WorldHeadMoveFate::ProvenNoEffect
        }
        _ => WorldHeadMoveFate::Unresolved,
    }
}

fn reachability_journal() -> OrderedJournalName {
    OrderedJournalName::new(GLOBAL_REACHABILITY_JOURNAL).expect("closed Home journal")
}

struct MandatoryHeadMove(Arc<dyn WorldHeadMoveFollower>);

impl OrderedJournalFollower for MandatoryHeadMove {
    fn is_mandatory(&self) -> bool {
        true
    }

    fn follow(
        &self,
        _lead: &OrderedJournalLead,
    ) -> Result<Vec<(OrderedJournalName, Vec<u8>)>, OrderedJournalFollowerRefusal> {
        Ok(vec![entry(self.0.as_ref())])
    }

    fn settle(&self, settled: OrderedJournalFollowerFate) {
        self.0.settle(fate(&settled));
    }
}
