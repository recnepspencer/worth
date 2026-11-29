//! Semi- and anti-joins over the pin's live adjacency lists.
use super::{borrowed, funding::{lookup_work, Funding}, witness::{tree_entry, QueryAdjacencyWitness}, CollectionRead, QueryPlanDenial};
use std::collections::BTreeMap;
use worth_execution::ExecutionMemoryReservation;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::borrowed_adjacency::RelationalAdjacencyVisit;
use worth_relational_contracts::internal_port::{
    aggregate_identity::pinned_witness::RelationalAdjacencyDirection,
    identity::data::EntityId,
    query::data::collection_plan::{QueryRelatedPolarity, QueryRelatedPredicate},
};
use worth_relational_storage::internal_port::storage::data::RecordLifecycleState;

#[derive(Default)]
pub(super) struct TargetMemo {
    verdicts: BTreeMap<EntityId, bool>,
    constants: Option<super::expression::BoundConstants>,
    memory: Option<ExecutionMemoryReservation>,
}

enum VisitStop {
    Match,
    Denial(QueryPlanDenial),
}

impl From<QueryPlanDenial> for VisitStop {
    fn from(denial: QueryPlanDenial) -> Self {
        Self::Denial(denial)
    }
}

impl CollectionRead<'_> {
    pub(super) fn related_matches(
        &mut self,
        anchor: EntityId,
        predicate: &QueryRelatedPredicate<'_>,
        memo: &mut TargetMemo,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<bool, QueryPlanDenial> {
        let projection = self.projection.clone();
        let kind = predicate.relation_kind;
        let direction = predicate.direction;
        let revision = projection
            .read_exact_adjacency_structural_revision_admitted(
                funding.request,
                anchor,
                kind,
                direction,
                |units| funding.work(units),
            )?
            .map_err(borrowed)?;
        self.witness.adjacency(
            QueryAdjacencyWitness {
                anchor,
                kind,
                direction,
                revision,
            },
            funding,
        )?;
        let mut scratch = funding.reserve(0)?;
        let mut remaining = predicate.max_related.map(|cap| cap.get());
        let visited = projection.try_visit_adjacency_ids(
            funding.request,
            anchor,
            kind,
            direction,
            |visit| {
                match visit {
                    RelationalAdjacencyVisit::Prepare { work, bytes } => {
                        funding.work(work)?;
                        funding.grow(
                            &mut scratch,
                            usize::try_from(bytes).map_err(|_| QueryPlanDenial::Unavailable)?,
                        )?;
                    }
                    RelationalAdjacencyVisit::List => {
                        funding.work(1)?;
                        self.adjacency_lists = self.adjacency_lists.saturating_add(1);
                    }
                    RelationalAdjacencyVisit::Acquired => {}
                    RelationalAdjacencyVisit::Relation(id) => {
                        if let Some(remaining) = &mut remaining {
                            *remaining = remaining
                                .checked_sub(1)
                                .ok_or(QueryPlanDenial::RelatedCandidateLimit)?;
                        }
                        funding.work(
                            projection
                                .exact_relation_metadata_read_work_bound()
                                .ok_or(QueryPlanDenial::Unavailable)?,
                        )?;
                        self.relation_reads = self.relation_reads.saturating_add(1);
                        if let Some(edge) = projection
                            .read_exact_relation_metadata(funding.request, id)
                            .map_err(borrowed)?
                            && edge.kind_id == kind
                            && edge.lifecycle == RecordLifecycleState::Live
                        {
                            let target = match direction {
                                RelationalAdjacencyDirection::Outgoing if edge.source == anchor => {
                                    edge.target
                                }
                                RelationalAdjacencyDirection::Incoming if edge.target == anchor => {
                                    edge.source
                                }
                                _ => return Ok(()),
                            };
                            if self.memoized_target(target, predicate, memo, funding)? {
                                return Err(VisitStop::Match);
                            }
                        }
                    }
                }
                Ok(())
            },
        )?;
        match visited {
            Ok(()) => Ok(predicate.polarity == QueryRelatedPolarity::NotExists),
            Err(VisitStop::Match) => Ok(predicate.polarity == QueryRelatedPolarity::Exists),
            Err(VisitStop::Denial(denial)) => Err(denial),
        }
    }

    fn memoized_target(
        &mut self,
        target: EntityId,
        predicate: &QueryRelatedPredicate<'_>,
        memo: &mut TargetMemo,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<bool, QueryPlanDenial> {
        funding.work(lookup_work(memo.verdicts.len()))?;
        if let Some(&verdict) = memo.verdicts.get(&target) {
            return Ok(verdict);
        }
        let verdict = self.matches(
            target,
            predicate.target_kind,
            &predicate.target,
            &mut memo.constants,
            funding,
        )?;
        if memo.memory.is_none() {
            memo.memory = funding.reserve(0)?;
        }
        funding.grow(&mut memo.memory, tree_entry::<(EntityId, bool)>())?;
        memo.verdicts.insert(target, verdict);
        Ok(verdict)
    }
}
