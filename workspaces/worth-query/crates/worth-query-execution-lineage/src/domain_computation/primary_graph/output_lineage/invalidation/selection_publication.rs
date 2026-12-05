//! Native publication witness for the binding and scope of a family member.

use std::sync::{Arc, Weak};

use im::OrdSet;
use worth_relational::facade::mvcc::CompanionPreflightStop;
use worth_relational::facade::runtime::PositionedRelationalSnapshot;

use super::fact_key::FactPostingKey;
use super::mark_state::MarkState;
use super::source_alignment::SnapshotAlignedMarkState;
use super::SourceInvalidationOwner;
use crate::domain_computation::primary_graph::output_lineage::{
    ProductCoordinate, RecordedSettlementIdentity, SemanticSource,
};

/// One installed publication event. The same settlement can be readmitted
/// again after another partition publishes, so its identity is not a revision.
#[derive(Debug)]
pub(crate) struct SelectionPublication {
    settlement: Arc<RecordedSettlementIdentity>,
    /// The source partition a completion published; absent for readmission.
    partition: Option<[u8; 32]>,
    /// The witness this event replaced in the same image. A weak link keeps
    /// only that allocation, so its address stays unique while it is held.
    previous: Option<Weak<SelectionPublication>>,
}

pub(crate) type SelectionPublications = im::OrdMap<SemanticSource, Arc<SelectionPublication>>;

impl SelectionPublication {
    pub(crate) fn generation_on(
        &self,
        occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
    ) -> Option<u64> {
        let coordinate = self.settlement.coordinate();
        (coordinate.occurrence == occurrence).then_some(coordinate.generation)
    }

    /// Whether this is the first publication after `observed` in its image,
    /// made by the `registrant`'s own commit for a partition the reader's
    /// wave replaced with that commit's applied output.
    pub(crate) fn publishes_overlay(
        &self,
        observed: Option<&Arc<Self>>,
        overlaid: &[[u8; 32]],
        registrant: ProductCoordinate,
    ) -> bool {
        let follows_observed = match (&self.previous, observed) {
            (None, None) => true,
            (Some(previous), Some(observed)) => {
                std::ptr::eq(previous.as_ptr(), Arc::as_ptr(observed))
            }
            _ => false,
        };
        follows_observed
            && self.settlement.coordinate() == registrant
            && self
                .partition
                .is_some_and(|partition| overlaid.contains(&partition))
    }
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
    partition: Option<[u8; 32]>,
    stable: bool,
) -> Result<OrdSet<Arc<RecordedSettlementIdentity>>, CompanionPreflightStop> {
    let source = identity.source();
    let previous = state.current_output_publications.get(source);
    if previous.is_some_and(|event| &event.settlement == identity) {
        return Ok(OrdSet::new());
    }
    let previous = previous.map(Arc::downgrade);
    state.current_output_publications.insert(
        source.clone(),
        Arc::new(SelectionPublication {
            settlement: Arc::clone(identity),
            partition,
            previous,
        }),
    );
    let mut work = super::logical_marking::WorthQueryNativeMarkingWork::default();
    let dirty = super::delivery::affected::mark_keys_where(
        state,
        &[FactPostingKey::CurrentOutputSource(source.clone())],
        &mut work,
        |state, row, ordinal| {
            // A certified equal successor preserves the selected member.
            // Its consumed-output edge already carries the equality proof.
            use crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact as Fact;
            !stable
                || !matches!(
                    row.fact_at(ordinal),
                    Some(Fact::CurrentOutput { observation })
                        if observation.includes_equal_member(state, identity)
                )
        },
    )?;
    super::delivery::propagate(state, dirty, &mut work)
}

impl SourceInvalidationOwner {
    pub(crate) fn selection_publication_image(
        &self,
        at: &PositionedRelationalSnapshot,
    ) -> Result<Option<Arc<MarkState>>, CompanionPreflightStop> {
        self.selected_family_image(at).map(|(state, _)| state)
    }

    pub(crate) fn selection_publications(
        &self,
        at: &PositionedRelationalSnapshot,
    ) -> Result<Option<SelectionPublications>, CompanionPreflightStop> {
        self.selection_publication_image(at)
            .map(|image| image.map(|state| state.current_output_publications.clone()))
    }

    pub(crate) fn selected_family_image(
        &self,
        at: &PositionedRelationalSnapshot,
    ) -> Result<(Option<Arc<MarkState>>, bool), CompanionPreflightStop> {
        let Some(cell) = self.cell_for_read(at)? else {
            return Ok((None, false));
        };
        let image = cell.read_image();
        let historical = image.position() > at.position();
        let state = SnapshotAlignedMarkState::select_image(image, at)
            .ok()
            .map(SnapshotAlignedMarkState::into_full_verification_state);
        Ok((state, historical))
    }
}

/// Whether a reader that saw `observed` is late where `current` is installed.
/// Only the registrant's own publication of an overlaid partition, directly
/// after the observed witness, is already part of the reader's answer.
pub(crate) fn late_after(
    current: Option<&Arc<SelectionPublication>>,
    observed: Option<&Arc<SelectionPublication>>,
    overlaid: &[[u8; 32]],
    registrant: ProductCoordinate,
) -> bool {
    current != observed
        && !current.is_some_and(|current| current.publishes_overlay(observed, overlaid, registrant))
}

pub(crate) fn publication<'state>(
    state: Option<&'state MarkState>,
    source: &SemanticSource,
) -> Option<&'state Arc<SelectionPublication>> {
    state?.current_output_publications.get(source)
}

/// Publication can precede settlement registration, even at the same Native
/// position. The selection keys are ordered before the other posting keys.
/// Lateness is judged in this image only: the registrant's own commit may
/// already have published the output its reader overlaid.
pub(crate) fn mark_late_observations(
    state: &MarkState,
    registrant: ProductCoordinate,
    facts: &crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
    projection: &super::settlement::PostingProjection,
    verified: Option<(&SelectionPublications, usize)>,
    dirty: &mut OrdSet<usize>,
) {
    use crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact as Fact;
    for (key, ordinals) in &projection.ordinals {
        let FactPostingKey::CurrentOutputSource(source) = key.as_ref() else {
            break;
        };
        for ordinal in ordinals {
            // A cutoff reverified this prefix against the selected image.
            // Only a publication after that proof can make its selection late.
            if verified.is_some_and(|(verified, prefix)| {
                *ordinal < prefix && verified.get(source) == publication(Some(state), source)
            }) {
                continue;
            }
            if let Some(Fact::CurrentOutput { observation }) = facts.get(*ordinal)
                && observation.publication_late(source, state, registrant)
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
            let affected = record(&mut state, identity, None, false).ok()?;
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
