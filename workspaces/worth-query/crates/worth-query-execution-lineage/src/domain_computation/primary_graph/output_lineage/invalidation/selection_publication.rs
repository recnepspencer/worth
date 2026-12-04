//! Native publication witness for the binding and scope of a family member.

use std::sync::Arc;

use im::OrdSet;
use worth_relational::facade::mvcc::CompanionPreflightStop;
use worth_relational::facade::runtime::PositionedRelationalSnapshot;

use super::fact_key::FactPostingKey;
use super::mark_state::MarkState;
use super::source_alignment::SnapshotAlignedMarkState;
use super::SourceInvalidationOwner;
use crate::domain_computation::primary_graph::output_lineage::{
    RecordedSettlementIdentity, SemanticSource,
};

/// One installed publication event. The same settlement can be readmitted
/// again after another partition publishes, so its identity is not a revision.
#[derive(Debug)]
pub(crate) struct SelectionPublication {
    settlement: Arc<RecordedSettlementIdentity>,
}

impl Eq for SelectionPublication {}

impl PartialEq for SelectionPublication {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

pub(crate) fn record(
    state: &mut MarkState,
    identity: &Arc<RecordedSettlementIdentity>,
) -> Result<OrdSet<Arc<RecordedSettlementIdentity>>, CompanionPreflightStop> {
    let source = identity.source();
    if state
        .current_output_publications
        .get(source)
        .is_some_and(|event| &event.settlement == identity)
    {
        return Ok(OrdSet::new());
    }
    state.current_output_publications.insert(
        source.clone(),
        Arc::new(SelectionPublication {
            settlement: Arc::clone(identity),
        }),
    );
    let mut work = super::logical_marking::WorthQueryNativeMarkingWork::default();
    let dirty = super::delivery::mark_keys(
        state,
        &[FactPostingKey::CurrentOutputSource(source.clone())],
        &mut work,
    )?;
    super::delivery::propagate(state, dirty, &mut work)
}

impl SourceInvalidationOwner {
    pub(crate) fn selection_publication_image(
        &self,
        at: &PositionedRelationalSnapshot,
    ) -> Result<Option<Arc<MarkState>>, CompanionPreflightStop> {
        let Some(cell) = self.cell_for_read(at)? else {
            return Ok(None);
        };
        Ok(
            SnapshotAlignedMarkState::select_image(cell.read_image(), at)
                .ok()
                .map(SnapshotAlignedMarkState::into_full_verification_state),
        )
    }
}

pub(crate) fn publication<'state>(
    state: Option<&'state MarkState>,
    source: &SemanticSource,
) -> Option<&'state Arc<SelectionPublication>> {
    state?.current_output_publications.get(source)
}

/// Publication can precede settlement registration, even at the same Native
/// position. The selection keys are ordered before the other posting keys.
pub(crate) fn mark_late_observations(
    state: &MarkState,
    facts: &crate::domain_computation::primary_graph::application_checkpoint::facts::FactPayload,
    projection: &super::settlement::PostingProjection,
    dirty: &mut OrdSet<usize>,
) {
    use crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact as Fact;
    for (key, ordinals) in &projection.ordinals {
        let FactPostingKey::CurrentOutputSource(source) = key.as_ref() else {
            break;
        };
        for ordinal in ordinals {
            if let Some(Fact::CurrentOutput { observation }) = facts.get(*ordinal)
                && observation.publication_changed(source, state)
            {
                dirty.insert(*ordinal);
            }
        }
    }
}

impl SourceInvalidationOwner {
    /// A performed output can become visible even if we cannot post its own
    /// settlement. Publish the selection cue separately. If that native edit
    /// cannot be installed, detach the derived branch image so consumers use
    /// full verification until registration rebuilds it.
    pub fn retain_output_selection_visibility(
        &self,
        branch: &worth_relational::facade::history::BranchId,
        identity: &Arc<RecordedSettlementIdentity>,
    ) {
        let slot = self
            .branches
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cells
            .get(branch)
            .cloned();
        let Some(slot) = slot else {
            return;
        };
        let Some(cell) = slot.admitted() else {
            return;
        };
        let image = cell.read_image();
        let mut state = (*image.payload().current).clone();
        let installed = (|| {
            let affected = record(&mut state, identity).ok()?;
            let cues =
                super::derived::completion_cues::PreparedCompletionCues::prepare(&state, &affected)
                    .ok()?;
            let mut root = (**image.payload()).clone();
            root.current = Arc::new(state);
            let mut prepared = self
                .prepare_root_replacement(cell, image, Arc::new(root))
                .ok()?;
            prepared.retain_completion_cues(Some(cues));
            prepared.install().ok()
        })();
        if installed.is_none() {
            let detached = {
                let mut branches = self
                    .branches
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if branches
                    .cells
                    .get(branch)
                    .is_some_and(|current| current.same_registration(&slot))
                {
                    branches.cells.remove(branch)
                } else {
                    None
                }
            };
            drop(detached);
        }
        drop(installed);
    }
}

mod court_doors_for_test;
