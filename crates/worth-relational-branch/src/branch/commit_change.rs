//! Join the sealed storage journal to its original canonical envelope once.
use super::maintenance::CommitChange;
use super::root::{
    RelationalBranchRoot, RelationalBranchRootCaptureDenial as Denial, RelationalRootRead,
};
use crate::history::data::{CanonicalCommitEnvelope, RelationalDescriptiveTouch as Touch};
use crate::identity::data::PartitionId;
use crate::storage::residency::PartitionHeadProbe;
use crate::storage::substrate::maintenance::{
    partition_records::project_records, ChangeWork, ChangedRecord, MaintenanceRefusal,
    MaintenanceRoute,
};
use crate::storage::RelationalPublishedPartitionDelta;
use crate::transactions::data::primitives::RecordRef;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_relational_storage::internal_port::storage::substrate::maintenance::partition_change::assemble_partition_change;
use worth_relational_storage::internal_port::storage::substrate::maintenance::partition_change::ChangedRecordOwnerPort as _;

/// Cost: changed slots times region/slot lookup paths, plus commit symbols.
pub fn build_commit_change(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    previous: Option<&RelationalBranchRoot>,
    residency: &crate::storage::residency::OperationResidency,
    delta: &RelationalPublishedPartitionDelta<'_>,
    envelope: Arc<CanonicalCommitEnvelope>,
    schema_changed: bool,
) -> Result<Arc<CommitChange>, Denial> {
    ChangeWork::run(execution, |work| {
        build(
            execution,
            previous,
            residency,
            delta,
            envelope,
            schema_changed,
            work,
        )
    })
}

fn build(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    previous: Option<&RelationalBranchRoot>,
    residency: &crate::storage::residency::OperationResidency,
    delta: &RelationalPublishedPartitionDelta<'_>,
    envelope: Arc<CanonicalCommitEnvelope>,
    schema_changed: bool,
    work: &mut ChangeWork<'_>,
) -> Result<Arc<CommitChange>, Denial> {
    let mut partitions = BTreeMap::new();
    let mut routes = BTreeSet::new();
    let mut created = Vec::new();
    let mut retired = Vec::new();
    // Before-images are admitted into the publishing operation's custody,
    // never into the root: the Head (or sparse) custody its preparation
    // admitted serves them without a second read.
    let previous = previous.map(|root| root.read_within(residency));
    for id in delta.partition_ids() {
        work.prepare(33, 512)?;
        let (overlay, journal) = delta
            .publication(id)
            .ok_or(Denial::PublishedPartitionMissing(id))?;
        let records = project_before(execution, previous.as_ref(), id, overlay, journal, work)?;
        for record in &records {
            add_record_routes(record, &mut routes);
            created.extend(record.created_identity().cloned());
            retired.extend(record.retired_identity().cloned());
        }
        routes.insert(MaintenanceRoute::Partition(id));
        partitions.insert(id, assemble_partition_change(journal.clone(), records));
    }
    if schema_changed {
        routes.insert(MaintenanceRoute::Schema);
    }
    add_touch_routes(&envelope, &mut routes, work)?;
    let mut required_symbols = BTreeSet::new();
    for (symbol, _) in &envelope.symbol_texts.entries {
        work.prepare(1, 256)?;
        required_symbols.insert(*symbol);
    }
    if !required_symbols.is_empty() {
        routes.insert(MaintenanceRoute::Symbols);
    }
    Ok(Arc::new(CommitChange {
        envelope: crate::history::data::canonical_commit_envelope::shared::SharedCanonicalCommitEnvelopeOwnerPort::from_arc(envelope),
        partitions,
        schema_changed,
        required_symbols,
        created,
        retired,
        routes,
    }))
}

/// The changed records of `id` against their before-images. A region held
/// only by sparse custody projects from its loaded pages; a page its journal
/// names but custody lacks is added, and a whole-region need demands the
/// whole Head, which refuses typed when it cannot fit.
fn project_before(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    previous: Option<&RelationalRootRead<'_>>,
    id: PartitionId,
    overlay: &crate::storage::overlay::PartitionState,
    journal: &crate::storage::overlay::PartitionMutationJournal,
    work: &mut ChangeWork<'_>,
) -> Result<Vec<ChangedRecord>, Denial> {
    use crate::storage::residency::RelationalResidencyDemandFailure as Failure;
    let denial = |failure| match failure {
        Failure::StorageUnavailable(cause) => Denial::StorageUnavailable(cause),
        Failure::Request(cause) => Denial::Execution(cause),
        Failure::Content(cause) => Denial::Content(cause),
    };
    let Some(root) = previous else {
        return Ok(project_records(id, None, overlay, journal, work)?);
    };
    // Each pass resolves one need; custody holds at most four sparse
    // generations before demanding the whole Head, so this terminates.
    for _ in 0..8 {
        let before = match root.probe_head_region(id) {
            PartitionHeadProbe::Absent => None,
            PartitionHeadProbe::Resident(view) => Some(view),
            PartitionHeadProbe::Sparse(lease) => {
                let latch = super::sparse_need_latch::SparseNeedLatch::default();
                let records =
                    project_records(id, Some(lease.view(&latch, false)), overlay, journal, work)?;
                let need = latch.take();
                let Some(need) = need else {
                    return Ok(records);
                };
                root.demand_region_sparse(execution, id, need)
                    .map_err(denial)?;
                continue;
            }
            PartitionHeadProbe::Cold => {
                root.demand_region_head_cached(execution, id)
                    .map_err(denial)?;
                Some(
                    root.accepted_head_region_view(id)
                        .ok_or(Denial::PublishedPartitionMissing(id))?,
                )
            }
        };
        return Ok(project_records(id, before, overlay, journal, work)?);
    }
    Err(Denial::StorageUnavailable(
        crate::storage::data::RelationalStorageUnavailable {
            subject: crate::storage::data::RelationalStorageSubject::Region(id),
            cause: crate::storage::data::RelationalStorageUnavailableCause::SourceUnavailable,
        },
    ))
}

fn add_record_routes(record: &ChangedRecord, routes: &mut BTreeSet<MaintenanceRoute>) {
    for state in [record.before.as_ref(), record.after.as_ref()]
        .into_iter()
        .flatten()
    {
        routes.insert(match &state.record {
            RecordRef::Entity(_) => MaintenanceRoute::EntityKind(state.kind),
            RecordRef::Relation(_) => MaintenanceRoute::RelationKind(state.kind),
        });
    }
}

fn add_touch_routes(
    envelope: &CanonicalCommitEnvelope,
    routes: &mut BTreeSet<MaintenanceRoute>,
    work: &mut ChangeWork<'_>,
) -> Result<(), MaintenanceRefusal> {
    for touch in envelope
        .descriptive_touches()
        .exact_touches()
        .into_iter()
        .flatten()
    {
        work.prepare(1, 512)?;
        let route = match touch {
            Touch::FieldRevision {
                kind, aspect, path, ..
            } => MaintenanceRoute::Field {
                kind: *kind,
                aspect: aspect.clone(),
                path: path.clone(),
            },
            Touch::IndexMembership { index, .. } | Touch::IndexDefinition { index } => {
                MaintenanceRoute::Index(*index)
            }
            Touch::EntityLifecycle { kind, .. } => MaintenanceRoute::EntityKind(*kind),
            Touch::RelationLifecycle { kind, .. }
            | Touch::RelationMembership { kind, .. }
            | Touch::AdjacencyRevision { kind, .. } => MaintenanceRoute::RelationKind(*kind),
            Touch::AspectRevision { .. }
            | Touch::AggregateTarget { .. }
            | Touch::ReachabilityRow { .. } => continue,
        };
        routes.insert(route);
    }
    Ok(())
}
