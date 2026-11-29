//! Stream one exact adjacency scope through the native collection operators.
use super::{
    Cause, CollectionRead, PinnedQueryPlan, QueryAdjacencyWitness, QueryCollectionOrdering,
    QueryPlanDenial, QueryPlanWitness, QueryRowPredicate, RelationalPinnedRead, borrowed,
    funding::Funding, ordering::{HeldKey, sort_rows}, predicate,
};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::{
    adjacency_revision_read::AdjacencyStructuralRevisionDenial,
    borrowed_adjacency::RelationalAdjacencyVisit,
    borrowed_records::{RelationalBorrowedRecordReadDenial, RelationalRelationMetadata},
    contracts::ProjectionAspectScope,
    view::VisibilityProjectionView,
};
use worth_relational_contracts::internal_port::{
    aggregate_identity::pinned_witness::RelationalAdjacencyDirection,
    identity::data::{EntityId, KindId, RelationId},
    storage::data::read_records::RecordLifecycleState,
};

pub enum RelatedQueryAdmission {
    IteratorBytes(u64),
    Candidate(EntityId),
    Selected,
}

/// Apply an optional row predicate and ordering on one anchored, immutable adjacency.
pub struct RelationalRelatedQueryPlan<'a> {
    pub anchor: EntityId,
    pub relation_kind: KindId,
    pub direction: RelationalAdjacencyDirection,
    pub kind: KindId,
    pub predicate: &'a QueryRowPredicate<'a>,
    pub ordering: Option<QueryCollectionOrdering<'a>>,
    pub admit_work: Option<&'a mut dyn FnMut(u64) -> Result<(), Cause>>,
    pub admit_read: &'a mut dyn FnMut(RelatedQueryAdmission) -> Result<(), Cause>,
}

pub struct RelationalRelatedQueryResult {
    rows: Vec<(RelationId, HeldKey)>,
    _slots: Option<ExecutionMemoryReservation>,
    pub witness: QueryPlanWitness,
    pub field_reads: usize,
    pub adjacency_lists: usize,
    pub relation_reads: usize,
    pub ordering_comparisons: usize,
}

impl RelationalRelatedQueryResult {
    pub fn rows(&self) -> impl ExactSizeIterator<Item = (RelationId, EntityId)> + '_ {
        self.rows
            .iter()
            .map(|(relation, row)| (*relation, row.key.entity))
    }
}

impl<Snapshot> PinnedQueryPlan<Snapshot> for RelationalRelatedQueryPlan<'_> {
    type Output = Result<RelationalRelatedQueryResult, QueryPlanDenial>;

    fn execute(
        mut self,
        read: &RelationalPinnedRead<Snapshot>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Self::Output {
        worth_relational_contracts::internal_port::query::data::collection_read_observation::record(
            |work| work.related_plans += 1,
        );
        let mut answer = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            let mut funding = Funding {
                request: execution,
                context,
                admit: self.admit_work.take(),
            };
            answer = Some(execute(read, &mut self, &mut funding));
        });
        match (stage, answer) {
            (Ok(_), Some(result)) => result,
            (Err(stop), answer) => match (Cause::from(stop), answer) {
                (Cause::NestedStopped, Some(Err(cause))) => Err(cause),
                (cause, _) => Err(cause.into()),
            },
            (Ok(_), None) => unreachable!("related collection stage completed"),
        }
    }
}

fn execute<Snapshot>(
    pin: &RelationalPinnedRead<Snapshot>,
    plan: &mut RelationalRelatedQueryPlan<'_>,
    funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
) -> Result<RelationalRelatedQueryResult, QueryPlanDenial> {
    let request = funding.request;
    let symbol_text = |symbol| pin.with_symbol_text(request, symbol, |text| text.cloned());
    let projection = pin.project_read();
    let mut read = CollectionRead {
        symbol_text: &symbol_text,
        availability: pin
            .coupled_chain_overlay()
            .map(|chain| chain.availability.as_ref()),
        projection: projection.clone(),
        witness: QueryPlanWitness::new(funding)?,
        field_reads: 0,
        adjacency_lists: 0,
        relation_reads: 0,
        ordering_comparisons: 0,
    };
    let revision = match projection.read_exact_adjacency_structural_revision_admitted(
        request,
        plan.anchor,
        plan.relation_kind,
        plan.direction,
        |units| funding.work(units),
    )? {
        Ok(revision) => revision,
        Err(RelationalBorrowedRecordReadDenial::ExactBasisRequired) => {
            funding.work(1)?;
            projection
                .bounded_adjacency_structural_revision(
                    request,
                    plan.anchor,
                    plan.relation_kind,
                    plan.direction,
                    1,
                )
                .map_err(|denial| match denial {
                    AdjacencyStructuralRevisionDenial::Execution(cause) => cause.into(),
                    _ => QueryPlanDenial::Unavailable,
                })?
                .revision()
        }
        Err(denial) => return Err(borrowed(denial)),
    };
    read.witness.adjacency(
        QueryAdjacencyWitness {
            anchor: plan.anchor,
            kind: plan.relation_kind,
            direction: plan.direction,
            revision,
        },
        funding,
    )?;
    let mut rows = Vec::new();
    let mut slots = funding.reserve(0)?;
    let mut scratch = funding.reserve(0)?;
    let mut iterator_bytes = 0u64;
    let mut constants = None;
    let fields = plan.ordering.as_ref().map(|ordering| ordering.fields);
    let has_predicate = !predicate::is_empty(plan.predicate);
    projection.try_visit_adjacency_ids(
        request,
        plan.anchor,
        plan.relation_kind,
        plan.direction,
        |visit| {
            match visit {
                RelationalAdjacencyVisit::List => {
                    funding.work(1)?;
                    read.adjacency_lists += 1;
                }
                RelationalAdjacencyVisit::Prepare { work, bytes } => {
                    funding.work(work)?;
                    iterator_bytes = iterator_bytes
                        .checked_add(bytes)
                        .ok_or(Cause::ChargedBytesOverflow)?;
                    (plan.admit_read)(RelatedQueryAdmission::IteratorBytes(iterator_bytes))?;
                    funding.grow(
                        &mut scratch,
                        usize::try_from(bytes).map_err(|_| Cause::ChargedBytesOverflow)?,
                    )?;
                }
                RelationalAdjacencyVisit::Acquired => {}
                RelationalAdjacencyVisit::Relation(id) => {
                    read.relation_reads += 1;
                    let Some(edge) = related_edge(&projection, id, funding)? else {
                        return Ok(());
                    };
                    if edge.kind_id != plan.relation_kind
                        || edge.lifecycle != RecordLifecycleState::Live
                    {
                        return Ok(());
                    }
                    let entity = match plan.direction {
                        RelationalAdjacencyDirection::Outgoing if edge.source == plan.anchor => {
                            edge.target
                        }
                        RelationalAdjacencyDirection::Incoming if edge.target == plan.anchor => {
                            edge.source
                        }
                        _ => return Ok(()),
                    };
                    if has_predicate {
                        (plan.admit_read)(RelatedQueryAdmission::Candidate(entity))?;
                        if !read.matches(
                            entity,
                            plan.kind,
                            plan.predicate,
                            &mut constants,
                            funding,
                        )? {
                            return Ok(());
                        }
                    }
                    (plan.admit_read)(RelatedQueryAdmission::Selected)?;
                    reserve_row(&mut rows, &mut slots, funding)?;
                    rows.push((id, read.key(entity, plan.kind, fields, funding)?));
                }
            }
            Ok::<_, QueryPlanDenial>(())
        },
    )??;
    sort_rows(
        &mut rows,
        false,
        &mut |(left_id, left), (right_id, right)| {
            let order = match fields {
                Some(fields) => read.compare_keys(&left.key, &right.key, fields, funding)?,
                None => {
                    funding.work(1)?;
                    std::cmp::Ordering::Equal
                }
            };
            Ok(order.then_with(|| left_id.cmp(right_id)))
        },
    )?;
    Ok(RelationalRelatedQueryResult {
        rows,
        _slots: slots,
        witness: read.witness,
        field_reads: read.field_reads,
        adjacency_lists: read.adjacency_lists,
        relation_reads: read.relation_reads,
        ordering_comparisons: read.ordering_comparisons,
    })
}

fn related_edge(
    projection: &VisibilityProjectionView,
    id: RelationId,
    funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
) -> Result<Option<RelationalRelationMetadata>, QueryPlanDenial> {
    if let Some(work) = projection.exact_relation_metadata_read_work_bound() {
        funding.work(work)?;
        return projection
            .read_exact_relation_metadata(funding.request, id)
            .map_err(borrowed);
    }
    funding.work(1)?;
    projection
        .relation_record_with_projection_scope(
            funding.request,
            id,
            ProjectionAspectScope::empty(),
            |record| {
                Some(RelationalRelationMetadata {
                    relation_id: record.relation_id(),
                    kind_id: record.kind_id(),
                    lifecycle: record.lifecycle(),
                    source: record.source(),
                    target: record.target(),
                })
            },
        )
        .map_err(Into::into)
}

fn reserve_row(
    rows: &mut Vec<(RelationId, HeldKey)>,
    slots: &mut Option<ExecutionMemoryReservation>,
    funding: &Funding<'_, '_, '_, '_, '_, '_>,
) -> Result<(), QueryPlanDenial> {
    if rows.len() == rows.capacity() {
        let old = rows.capacity();
        let new = old
            .checked_mul(2)
            .ok_or(Cause::ChargedBytesOverflow)?
            .max(4);
        let size = size_of::<(RelationId, HeldKey)>();
        let growth = (new - old)
            .checked_mul(size)
            .ok_or(Cause::ChargedBytesOverflow)?;
        let _copy =
            funding.reserve(old.checked_mul(size).ok_or(Cause::ChargedBytesOverflow)? as u64)?;
        funding.grow(slots, growth)?;
        rows.try_reserve_exact(new - old)
            .map_err(|_| Cause::AllocationFailed)?;
    }
    Ok(())
}
