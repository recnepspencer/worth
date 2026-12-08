//! Reading what an inspection shows of one pinned commit.
//!
//! Complexity: a kind's records are one bounded kind scan; a record's edges are
//! one bounded adjacency read per disclosed relation kind that joins its kind,
//! and one exact read per referenced or adjacent record.
use std::convert::Infallible;

use worth_execution::ExecutionRequest;
use worth_query_installation::facade::{ApplicationFieldBindingOwnerKind, ApplicationSchema};
use worth_relational::facade::branch::RelationalBranchBasisDenial;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::{
    AdjacencyTruthReadLimitExceeded, EntityKindTruthReadLimitExceeded, VisibilityProjectionView,
};
use worth_relational::facade::storage::RecordLifecycleState;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;

use super::super::emergency_elevation::ElevationKinds;
use super::super::policies::FieldRef;
use super::super::records::{fields, referenced, Fields};
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::{
    WorthQueryInspectedEdge, WorthQueryInspectedField, WorthQueryInspectedKind,
    WorthQueryInspectedRecord, WorthQueryInspectedValue, WorthQueryInspection,
};
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

mod blobs;
mod naming;

pub use blobs::inspect_blob_field;

/// The most slots and records one kind scan may examine.
const KIND_SCAN_WORK: usize = 1 << 20;

/// Every live record of `entity` at `selected`'s commit that `inspection` shows.
pub fn inspect_records<Schema: ApplicationSchema>(
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    execution: &ExecutionRequest<'_, '_>,
    inspection: &WorthQueryInspection,
    entity: &str,
) -> Result<WorthQueryInspectedKind, Denial> {
    let layout = &selected.application().inner.primary_provider;
    let layout = layout.graph_ref().layout_ref();
    let kind = layout.entity_kind(entity);
    let Some(kind) = kind.filter(|kind| layout.is_application_entity_kind(*kind)) else {
        return Ok(WorthQueryInspectedKind::Unknown);
    };
    if !inspection.inspects(kind) {
        return Ok(WorthQueryInspectedKind::Withheld);
    }
    read(selected, execution, inspection, |reader| {
        reader.records(kind)
    })
    .map(WorthQueryInspectedKind::Records)
}

/// Every live relation joining `record` to a record `inspection` shows, at
/// `selected`'s commit, as far as its relation kind is disclosed.
pub fn inspect_edges<Schema: ApplicationSchema>(
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    execution: &ExecutionRequest<'_, '_>,
    inspection: &WorthQueryInspection,
    record: &WorthQueryInspectedRecord,
) -> Result<Vec<WorthQueryInspectedEdge>, Denial> {
    read(selected, execution, inspection, |reader| {
        reader.edges(record)
    })
}

fn read<Schema: ApplicationSchema, T>(
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    execution: &ExecutionRequest<'_, '_>,
    inspection: &WorthQueryInspection,
    body: impl FnOnce(&Reader<'_, '_, '_>) -> Result<T, Denial>,
) -> Result<T, Denial> {
    let application = selected.application();
    let provider = &application.inner.primary_provider;
    let graph = provider.graph_ref();
    let layout = graph.layout_ref();
    let elevation = ElevationKinds::installed(application);
    let basis = selected.product().relational_basis();
    graph.with_runtime(execution, |runtime| {
        let view = runtime
            .read_truth()
            .project_observation(&basis.observation())
            .map_err(unprojected)?;
        body(&Reader {
            view,
            execution,
            layout: &layout,
            inspection,
            elevation: &elevation,
        })
    })
}

/// Why the pinned commit cannot be projected. An execution stop keeps its own
/// cause; every other basis refusal means the commit is no longer readable
/// here, so its history is unavailable.
fn unprojected(cause: RelationalBranchBasisDenial) -> Denial {
    use RelationalBranchBasisDenial as Basis;
    match cause {
        Basis::Cancelled => Denial::Read(RelationalExecutionDenialCause::Cancelled),
        Basis::TimedOut => Denial::Read(RelationalExecutionDenialCause::DeadlineElapsed),
        Basis::MalformedDescriptor
        | Basis::UnsupportedDescriptorVersion { .. }
        | Basis::ForeignRuntime { .. }
        | Basis::UnknownBranch(_)
        | Basis::ArchivedBranch(_)
        | Basis::DeletingBranch(_)
        | Basis::StaleReferenceGeneration
        | Basis::WrongBranchLocalTruthVersion
        | Basis::EmptyCommittedTargetMismatch
        | Basis::WrongImmutableTarget
        | Basis::MixedAxis(_)
        | Basis::MaterializationUnavailable
        | Basis::UnavailableRetainedTarget
        | Basis::RetentionCapacityExhausted
        | Basis::RetentionIdentityExhausted
        | Basis::SnapshotIdentityExhausted
        | Basis::OwnerUnavailable
        | Basis::OwnerFailure => Denial::HistoryUnavailable,
    }
}

struct Reader<'a, 'e, 'f> {
    view: VisibilityProjectionView,
    execution: &'a ExecutionRequest<'e, 'f>,
    layout: &'a WorthQueryPrimaryGraphLayout,
    inspection: &'a WorthQueryInspection,
    elevation: &'a ElevationKinds,
}

impl Reader<'_, '_, '_> {
    fn records(&self, kind: KindId) -> Result<Vec<WorthQueryInspectedRecord>, Denial> {
        let scan = (self
            .view
            .bounded_entities_of_kind(self.execution, kind, KIND_SCAN_WORK)?)
        .map_err(|EntityKindTruthReadLimitExceeded { .. }| Denial::WalkBudgetExhausted)?;
        let mut records = Vec::new();
        for held in scan.records() {
            let state = held.authoritative_aspect_state.as_ref();
            if held.lifecycle != RecordLifecycleState::Live {
                continue;
            }
            let Some(target) = self.target(kind, held.entity_id, state) else {
                continue;
            };
            let shown = fields(state, |field| {
                self.inspection.shown.shows_column(kind, field)
            });
            let fields = self.values(shown, Some(kind))?;
            records.push(WorthQueryInspectedRecord {
                id: held.entity_id,
                kind,
                target,
                fields,
            });
        }
        Ok(records)
    }

    fn edges(
        &self,
        record: &WorthQueryInspectedRecord,
    ) -> Result<Vec<WorthQueryInspectedEdge>, Denial> {
        let mut edges = Vec::new();
        for relation in self.layout.application_relation_kinds() {
            let hidden = !self.inspection.is_whole()
                && self.elevation.relation_by_kind(relation) == Some(true);
            if hidden || !self.inspection.shown.shows_relation(relation) {
                continue;
            }
            let mut name = |_| Ok::<(), Infallible>(());
            let owner = ApplicationFieldBindingOwnerKind::Relation;
            let Ok(Some(name)) = self.layout.record_name_admitted(owner, relation, &mut name)
            else {
                continue;
            };
            let Some(shape) = self.layout.relation(name) else {
                continue;
            };
            for outgoing in [true, false] {
                let end = if outgoing { shape.from } else { shape.to };
                if end == record.kind {
                    self.adjacent((record.id, relation, name), outgoing, &mut edges)?;
                }
            }
        }
        Ok(edges)
    }

    fn adjacent(
        &self,
        (id, relation, name): (EntityId, KindId, &str),
        outgoing: bool,
        edges: &mut Vec<WorthQueryInspectedEdge>,
    ) -> Result<(), Denial> {
        let (view, execution) = (&self.view, self.execution);
        let read = match outgoing {
            true => view.bounded_outgoing_relations_of_kind(execution, id, relation, None)?,
            false => view.bounded_incoming_relations_of_kind(execution, id, relation, None)?,
        };
        for held in read
            .map_err(|AdjacencyTruthReadLimitExceeded { .. }| Denial::WalkBudgetExhausted)?
            .into_records()
        {
            if held.lifecycle != RecordLifecycleState::Live {
                continue;
            }
            let other = if outgoing { held.target } else { held.source };
            let Some(other) = self.resolve(other)? else {
                continue;
            };
            // Relation disclosure grants adjacency. Payload columns require
            // whole-product disclosure.
            let payload = match self.inspection.is_whole() {
                true => self.values(
                    fields(held.authoritative_aspect_state.as_ref(), |_| true),
                    None,
                )?,
                false => Vec::new(),
            };
            edges.push(WorthQueryInspectedEdge {
                relation: name.to_owned(),
                outgoing,
                other,
                payload,
            });
        }
        Ok(())
    }

    fn values(
        &self,
        held: Fields,
        entity: Option<KindId>,
    ) -> Result<Vec<WorthQueryInspectedField>, Denial> {
        let mut shown = Vec::with_capacity(held.len());
        for (column, value) in held {
            use super::super::secret_projection;
            let secret =
                entity.is_some_and(|kind| secret_projection::is_secret(self.layout, kind, &column));
            let FieldRef { aspect, field } = column;
            let value = if secret {
                WorthQueryInspectedValue::Secret(secret_projection::summary(&value))
            } else {
                match referenced(&value) {
                    Some(id) => WorthQueryInspectedValue::Reference(self.resolve(id)?),
                    None => WorthQueryInspectedValue::Scalar(value),
                }
            };
            shown.push((aspect.as_str().to_owned(), field.as_str().to_owned(), value));
        }
        Ok(shown)
    }
}
