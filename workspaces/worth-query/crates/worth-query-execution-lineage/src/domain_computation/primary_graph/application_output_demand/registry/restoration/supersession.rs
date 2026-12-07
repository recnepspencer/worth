//! Supersession of older observations of the same restored semantic source.
use std::cmp::Ordering;
use std::sync::Arc;

use super::super::{
    held_successor::HeldRequiredSuccessor,
    lifecycle::closed_retirement::held_by_row,
    refreshed_rejoin::{occurrence_rows, refresh_order},
    supersession::superseded_denial,
    DemandRecord, DemandRegistryState, WorthQueryRetainedOutputDemandSource,
};
use super::*;

#[derive(Default)]
pub(super) struct RetiredPredecessors {
    rows: Vec<DemandRecord>,
    sources: Vec<WorthQueryRetainedOutputDemandSource>,
    successors: Vec<HeldRequiredSuccessor>,
    claims: Vec<Arc<WorthQueryOutputDemandKey>>,
}

impl DemandRegistryState {
    pub(super) fn prepare_restored_predecessors(
        &self,
        successor: &WorthQueryOutputDemandKey,
    ) -> Result<Vec<WorthQueryOutputDemandKey>, WorthQueryOutputDemandDenial> {
        let mut predecessors = Vec::new();
        for (key, record) in occurrence_rows(&self.records, successor)
            .filter(|(key, _)| key.same_semantic_source(successor))
        {
            match refresh_order(key, successor) {
                Some(Ordering::Greater) => return Err(superseded_denial(&successor.producer)),
                Some(Ordering::Less) => {
                    if drives_output(record) {
                        return Err(WorthQueryOutputDemandDenial::new(
                            WorthQueryOutputDemandDenialKind::SchedulingDeferred,
                            "an earlier observation still holds an output advance",
                        ));
                    }
                    if super::super::admission::accepts_semantic_join(record) {
                        predecessors.push(key.clone());
                    }
                }
                _ => {}
            }
        }
        Ok(predecessors)
    }

    pub(super) fn supersede_restored_predecessors(
        &mut self,
        predecessors: Vec<WorthQueryOutputDemandKey>,
    ) -> RetiredPredecessors {
        let mut retired = RetiredPredecessors::default();
        for key in predecessors {
            retired.sources.extend(self.stop_predecessor(&key));
            let mut record = self
                .records
                .get_mut(&key)
                .expect("stopped predecessor is retained");
            retired.successors.extend(record.held_successor.take());
            if record.interests == 0 && record.framework_required_count == 0 {
                record.release_obligations();
            }
            let unheld = !held_by_row(&record);
            let can_release_claims =
                record.framework_required_count == 0 && !record.pending_cleanup_queued;
            let note = record.closed_cleanup.queued_note();
            record.finish();
            if unheld {
                let mut retire =
                    |state: &mut DemandRegistryState| state.retire_row(&key, &mut retired.rows);
                let claims = match note {
                    Some(note) => self.take_closed_note(note).prune(retire),
                    None => retire(self),
                };
                retired.claims.extend(claims);
            } else if can_release_claims {
                retired
                    .claims
                    .extend(self.release_displaced_prerequisites(&key));
            }
        }
        retired
    }
}

fn drives_output(record: &DemandRecord) -> bool {
    record.prepared_prerequisite_claims != 0
        || match &record.state {
            DemandState::Scheduling | DemandState::Running => true,
            DemandState::Output(progress) => {
                matches!(
                    progress.advancement(),
                    WorthQueryOutputAdvancement::Claimed(_)
                ) || matches!(&progress.checkpoint,
                        Some(WorthQueryOutputCheckpoint::PublicationPending { owner, .. }) if !owner.is_closed())
            }
            _ => false,
        }
}
