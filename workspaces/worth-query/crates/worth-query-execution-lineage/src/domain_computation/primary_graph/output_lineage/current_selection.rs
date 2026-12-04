//! The observed family answer and its producer-qualified publication frontier.

use std::sync::{Arc, Weak};

use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding as Scope;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::PositionedRelationalSnapshot;

use super::invalidation::output_availability::observation::{
    bind_owner, publication_admission_stop, SourcePublicationReader,
};
use super::invalidation::selection_publication::{publication, SelectionPublication};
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
type Frontier = Vec<(Publication, String)>;
type Replacement = (Option<TypeId>, [u8; 32]);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SelectionAnswer {
    ObsoleteSource,
    Missing,
    Unique(EntityId),
    Ambiguous(Vec<EntityId>),
}

impl SelectionAnswer {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ObsoleteSource => "obsolete-source",
            Self::Missing => "missing",
            Self::Unique(_) => "unique",
            Self::Ambiguous(_) => "ambiguous",
        }
    }

    pub fn entities(&self) -> &[EntityId] {
        match self {
            Self::Unique(entity) => std::slice::from_ref(entity),
            Self::Ambiguous(entities) => entities,
            Self::Missing | Self::ObsoleteSource => &[],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FamilySelectionAddress {
    pub runtime: u64,
    pub schema: ApplicationSchemaBindingIdentity,
    pub scope: Scope,
    pub family: &'static str,
}

pub(crate) struct SelectedFamilyFrontier {
    coordinate: ProductCoordinate,
    replaced: Vec<Replacement>,
    selected: PositionedRelationalSnapshot,
    publications: Vec<(SemanticSource, Option<Arc<SelectionPublication>>)>,
    candidates: Frontier,
    excluded: Vec<usize>,
    owner: Weak<dyn SourcePublicationReader>,
    lineage: WeakOutputLineage,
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
    ) -> Arc<Self> {
        let mut publications: Vec<_> = resolution
            .sources
            .iter()
            .map(|source| (source.clone(), publication(image, source).cloned()))
            .collect();
        publications.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        let candidates = resolution
            .candidates
            .iter()
            .map(|candidate| {
                (
                    Arc::clone(&candidate.settlement_identity),
                    candidate.output_role.clone(),
                )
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
        })
    }

    fn remains_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        image: &FactReadImage<'_>,
        address: &FamilySelectionAddress,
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
        let state = owner
            .selection_image(&selected)
            .map_err(publication_admission_stop)?;
        if state.is_none() && selected.position() != self.selected.position() {
            return Ok(false);
        }
        if self
            .publications
            .iter()
            .any(|(source, expected)| publication(state.as_deref(), source) != expected.as_ref())
        {
            return Ok(false);
        }
        let lineage = self.lineage.upgrade().ok_or(Stop::Unavailable)?;
        // A later Native position may expose a newer Product generation.
        // An empty publication image could also be a freshly minted cell
        // after a failed registration. Include newer indexed heads in both
        // cases, even when they carry no installed selection witness.
        let original_ceiling = selected.position() == self.selected.position()
            && self
                .publications
                .iter()
                .any(|(_, witness)| witness.is_some());
        let generation = if original_ceiling {
            self.coordinate.generation
        } else {
            u64::MAX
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
            )
            .map_err(publication_admission_stop)?;
        let same_frontier = resolved.family_installed
            && !resolved.ambiguous_publication
            && resolved
                .candidates
                .iter()
                .map(|candidate| {
                    (
                        &candidate.settlement_identity,
                        candidate.output_role.as_str(),
                    )
                })
                .eq(self
                    .candidates
                    .iter()
                    .map(|(identity, role)| (identity, role.as_str())));
        if !same_frontier {
            return Ok(false);
        }
        for &ordinal in &self.excluded {
            if !owner.excludes_current_candidate(
                &resolved.candidates[ordinal],
                execution,
                image.runtime,
                image.before,
                &selected,
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub struct ObservedCurrentOutput {
    pub(crate) address: FamilySelectionAddress,
    pub(crate) producer: EntityId,
    pub(crate) producer_kind: KindId,
    pub(crate) answer: SelectionAnswer,
    pub(crate) frontier: Option<Arc<SelectedFamilyFrontier>>,
}

impl ObservedCurrentOutput {
    pub(crate) fn has_excluded_candidates(&self) -> bool {
        self.frontier
            .as_ref()
            .is_some_and(|frontier| !frontier.excluded.is_empty())
    }

    pub(crate) fn producer(&self) -> EntityId {
        self.producer
    }

    pub(crate) fn sources(&self) -> impl Iterator<Item = &SemanticSource> {
        self.frontier
            .iter()
            .flat_map(|frontier| frontier.publications.iter().map(|(source, _)| source))
    }

    pub(crate) fn publication_changed(
        &self,
        source: &SemanticSource,
        image: &super::invalidation::mark_state::MarkState,
    ) -> bool {
        self.frontier.as_ref().is_some_and(|frontier| {
            frontier
                .publications
                .binary_search_by(|(key, _)| key.cmp(source))
                .is_ok_and(|index| {
                    publication(Some(image), source) != frontier.publications[index].1.as_ref()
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
                frontier.remains_equal(execution, image, &self.address)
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
