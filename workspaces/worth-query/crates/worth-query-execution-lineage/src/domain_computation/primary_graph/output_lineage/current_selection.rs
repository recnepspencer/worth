//! The observed family answer and its producer-qualified publication frontier.

use std::sync::{Arc, Weak};
pub(crate) mod owned;
use owned::OwnedFamilyFrontier;

use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding as Scope;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::PositionedRelationalSnapshot;

use super::invalidation::full_verification::{equality::terminal, FullVerificationDecision};
use super::invalidation::mark_state::MarkState;
use super::invalidation::output_availability::observation::{
    bind_owner, publication_admission_stop, SourcePublicationReader,
};
use super::invalidation::selection_publication::{late_after, publication, SelectionPublication};
use super::invalidation::SourceInvalidationOwner;
use super::{
    ProductCoordinate, RecordedSettlementIdentity, SemanticSource, SharedOutputLineage,
    WeakOutputLineage, WorthQueryCurrentOutputFamilyResolution,
};
use crate::domain_computation::primary_graph::application_attempt::fact::{
    image::FactReadImage, WorthQuerySourceCurrentnessFailure as Stop,
};
use crate::equality_type_id::EqualityTypeId as TypeId;

type Publication = Arc<RecordedSettlementIdentity>;
#[derive(PartialEq, Eq)]
struct SelectedCandidate {
    settlement: Publication,
    role: String,
    entity: Option<EntityId>,
}

type Frontier = Vec<SelectedCandidate>;

/// The witness a reader saw for one family source in its selected image.
#[derive(PartialEq, Eq)]
struct ObservedPublication {
    source: SemanticSource,
    witness: Option<Arc<SelectionPublication>>,
    /// Partitions of this source the reader's wave replaced with its own
    /// applied output, which that wave's commit then publishes.
    overlaid: Vec<[u8; 32]>,
}

type Replacement = (Option<TypeId>, [u8; 32]);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SelectionAnswer {
    ObsoleteSource,
    Missing,
    Unique(EntityId),
    Ambiguous(Vec<EntityId>),
}

impl SelectionAnswer {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::ObsoleteSource => "obsolete-source",
            Self::Missing => "missing",
            Self::Unique(_) => "unique",
            Self::Ambiguous(_) => "ambiguous",
        }
    }

    pub(crate) fn entities(&self) -> &[EntityId] {
        match self {
            Self::Unique(entity) => std::slice::from_ref(entity),
            Self::Ambiguous(entities) => entities,
            Self::Missing | Self::ObsoleteSource => &[],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FamilySelectionAddress {
    pub(crate) runtime: u64,
    pub(crate) schema: ApplicationSchemaBindingIdentity,
    pub(crate) scope: Scope,
    pub(crate) family: &'static str,
}

pub(crate) struct SelectedFamilyFrontier {
    coordinate: ProductCoordinate,
    replaced: Vec<Replacement>,
    selected: PositionedRelationalSnapshot,
    publications: Vec<ObservedPublication>,
    candidates: Frontier,
    excluded: Vec<usize>,
    owner: Weak<dyn SourcePublicationReader>,
    lineage: WeakOutputLineage,
    owned: Option<OwnedFamilyFrontier>,
}

impl SelectedFamilyFrontier {
    pub(crate) fn observe(
        coordinate: ProductCoordinate,
        replaced: &[Replacement],
        selected: PositionedRelationalSnapshot,
        resolution: &WorthQueryCurrentOutputFamilyResolution,
        excluded: Vec<usize>,
        image: Option<&super::invalidation::mark_state::MarkState>,
        owner: &Arc<SourceInvalidationOwner>,
        lineage: &SharedOutputLineage,
        owned: Option<OwnedFamilyFrontier>,
    ) -> Arc<Self> {
        let mut publications: Vec<_> = resolution
            .sources
            .iter()
            .map(|(source, overlaid)| ObservedPublication {
                source: source.clone(),
                witness: publication(image, source).cloned(),
                overlaid: overlaid.clone(),
            })
            .collect();
        publications.sort_unstable_by(|a, b| a.source.cmp(&b.source));
        let candidates = resolution
            .candidates
            .iter()
            .map(|candidate| SelectedCandidate {
                settlement: Arc::clone(&candidate.settlement_identity),
                role: candidate.output_role.clone(),
                entity: candidate
                    .correspondence
                    .active_entity_for_role(&candidate.output_role),
            })
            .collect();
        Arc::new(Self {
            coordinate,
            replaced: replaced.to_vec(),
            selected,
            publications,
            candidates,
            excluded,
            owner: bind_owner(owner),
            lineage: lineage.downgrade(),
            owned,
        })
    }

    fn remains_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        image: &FactReadImage<'_>,
        address: &FamilySelectionAddress,
        answer: &SelectionAnswer,
    ) -> Result<bool, Stop> {
        let selected = image
            .runtime
            .read_truth()
            .positioned_snapshot(image.before)
            .map_err(|_| Stop::Unavailable)?;
        if selected.runtime_instance_id() != self.selected.runtime_instance_id()
            || selected.branch_id() != self.selected.branch_id()
            || selected.position() < self.selected.position()
        {
            return Ok(false);
        }

        let owner = self.owner.upgrade().ok_or(Stop::Unavailable)?;
        let (state, historical) = owner
            .selection_image(&selected)
            .map_err(publication_admission_stop)?;
        if state.is_none() && (historical || selected.position() != self.selected.position()) {
            return Ok(false);
        }
        let permits_equal_outputs = !answer.entities().is_empty() && self.excluded.is_empty();
        if !permits_equal_outputs
            && self.publications.iter().any(|observed| {
                publication(state.as_deref(), &observed.source) != observed.witness.as_ref()
            })
        {
            return Ok(false);
        }
        let lineage = self.lineage.upgrade().ok_or(Stop::Unavailable)?;
        // A retained Native image bounds historical publications. Its
        // covered source witnesses also identify scoped publications newer
        // than the reader's Product generation.
        let generation = if historical {
            self.publications
                .iter()
                .filter_map(|observed| {
                    publication(state.as_deref(), &observed.source)
                        .and_then(|witness| witness.generation_on(self.coordinate.occurrence))
                })
                .fold(self.coordinate.generation, u64::max)
        } else {
            u64::MAX
        };
        let origins = match &self.owned {
            Some(owned) => match owned.at(execution, image, &selected, &self.selected, address)? {
                Some(origins) => Some(origins),
                None => return Ok(false),
            },
            None => None,
        };
        let resolved = lineage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .resolve_current_family_overlaid(
                execution,
                address.runtime,
                &address.schema,
                address.scope,
                address.family,
                self.coordinate.occurrence,
                generation,
                &self.replaced,
                |partition, row| {
                    Ok(origins.as_ref().is_none_or(|origins| {
                        partition
                            .and_then(|partition| origins.get(&partition).copied())
                            .is_some_and(|origin| row.checkpoint_origin_commit() == Some(origin))
                    }))
                },
            )
            .map_err(publication_admission_stop)?;
        if !resolved.family_installed
            || resolved.ambiguous_publication
            || resolved.candidates.len() != self.candidates.len()
        {
            return Ok(false);
        }
        let equality = state.as_deref().filter(|_| permits_equal_outputs);
        for (ordinal, (actual, observed)) in
            resolved.candidates.iter().zip(&self.candidates).enumerate()
        {
            if actual.output_role != observed.role
                || actual
                    .correspondence
                    .active_entity_for_role(&actual.output_role)
                    != observed.entity
            {
                return Ok(false);
            }
            let was_excluded = self.excluded.binary_search(&ordinal).is_ok();
            let expected = if was_excluded {
                FullVerificationDecision::Changed
            } else if same_output(equality, &observed.settlement, &actual.settlement_identity) {
                continue;
            } else if permits_equal_outputs && observed.entity.is_some() {
                // A new settlement may preserve the role and entity before an
                // equality link is installed. Compare that actual candidate.
                FullVerificationDecision::Current
            } else {
                return Ok(false);
            };
            if owner.compare_current_candidate(
                actual,
                execution,
                image.runtime,
                image.before,
                &selected,
            )? != Some(expected)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn same_output(equality: Option<&MarkState>, observed: &Publication, actual: &Publication) -> bool {
    observed == actual
        || equality.is_some_and(|state| {
            matches!((terminal(state, observed), terminal(state, actual)),
                (Ok(observed), Ok(actual)) if observed == actual)
        })
}

pub(crate) struct ObservedCurrentOutput {
    pub(crate) address: FamilySelectionAddress,
    pub(crate) producer: EntityId,
    pub(crate) producer_kind: KindId,
    pub(crate) answer: SelectionAnswer,
    pub(crate) frontier: Option<Arc<SelectedFamilyFrontier>>,
}

impl ObservedCurrentOutput {
    pub(crate) fn includes_equal_member(&self, state: &MarkState, identity: &Publication) -> bool {
        self.frontier.as_ref().is_some_and(|frontier| {
            !self.answer.entities().is_empty()
                && frontier.excluded.is_empty()
                && frontier.candidates.iter().any(|candidate| {
                    candidate.entity.is_some()
                        && same_output(Some(state), &candidate.settlement, identity)
                })
        })
    }

    pub(crate) fn has_excluded_candidates(&self) -> bool {
        self.frontier
            .as_ref()
            .is_some_and(|frontier| !frontier.excluded.is_empty())
    }

    pub(crate) fn producer(&self) -> EntityId {
        self.producer
    }

    pub(crate) fn sources(&self) -> impl Iterator<Item = &SemanticSource> {
        self.frontier.iter().flat_map(|frontier| {
            frontier
                .publications
                .iter()
                .map(|observed| &observed.source)
        })
    }

    /// Whether `image` published `source` after this reader saw it. The one
    /// exception is the publication the registrant's own commit made of a
    /// partition the reader's wave replaced: the answer already includes that
    /// output. Any other publication, including a second one, is late.
    pub(crate) fn publication_late(
        &self,
        source: &SemanticSource,
        image: &super::invalidation::mark_state::MarkState,
        registrant: ProductCoordinate,
    ) -> bool {
        self.frontier.as_ref().is_some_and(|frontier| {
            frontier
                .publications
                .binary_search_by(|observed| observed.source.cmp(source))
                .is_ok_and(|index| {
                    let observed = &frontier.publications[index];
                    late_after(
                        publication(Some(image), source),
                        observed.witness.as_ref(),
                        &observed.overlaid,
                        registrant,
                    )
                })
        })
    }

    pub(crate) fn remains_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        image: &FactReadImage<'_>,
    ) -> Result<bool, Stop> {
        let live = image
            .live_kind(execution, self.producer)
            .map_err(Stop::Execution)?
            .flatten()
            == Some(self.producer_kind);
        match (&self.answer, &self.frontier) {
            (SelectionAnswer::ObsoleteSource, _) => Ok(!live),
            (_, Some(frontier)) if live => {
                for entity in self.answer.entities() {
                    if image
                        .live_kind(execution, *entity)
                        .map_err(Stop::Execution)?
                        .flatten()
                        .is_none()
                    {
                        return Ok(false);
                    }
                }
                frontier.remains_equal(execution, image, &self.address, &self.answer)
            }
            _ => Ok(false),
        }
    }
}

impl std::fmt::Debug for ObservedCurrentOutput {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output
            .debug_struct("ObservedCurrentOutput")
            .field("address", &self.address)
            .field("answer", &self.answer)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ObservedCurrentOutput {
    fn eq(&self, other: &Self) -> bool {
        self.address == other.address
            && self.answer == other.answer
            && match (&self.frontier, &other.frontier) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.candidates == b.candidates
                        && a.excluded == b.excluded
                        && a.publications == b.publications
                }
                _ => false,
            }
    }
}

impl Eq for ObservedCurrentOutput {}
