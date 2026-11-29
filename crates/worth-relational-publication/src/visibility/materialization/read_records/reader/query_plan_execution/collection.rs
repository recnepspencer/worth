//! Ordinary collection execution shares the retained projection of either pin.
mod edge_fields;
mod expression;
mod funding;
mod ordering;
pub use ordering::{read_order, stable_read_order};
mod predicate;
mod related;
mod related_collection;
mod text;
mod witness;

use self::{edge_fields::EdgeFieldSelection, funding::Funding, ordering::OrderedRows, related::TargetMemo};
pub use self::edge_fields::QueryRelationFieldWitness;
pub use self::related_collection::{RelatedQueryAdmission, RelationalRelatedQueryPlan, RelationalRelatedQueryResult};
pub use self::witness::{QueryAdjacencyWitness, QueryPlanWitness};
use super::{PinnedQueryPlan, RelationalPinnedRead};
use worth_execution::ExecutionRequest;
use worth_foundational::expression_api::ExpressionDenial;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::{
    borrowed_records::RelationalBorrowedRecordReadDenial,
    coupled_availability::CoupledReadAvailability, view::VisibilityProjectionView,
};
use worth_relational_contracts::internal_port::{
    execution::denial_cause::RelationalExecutionDenialCause as Cause,
    identity::data::EntityId,
    symbols::data::{stored_text::StoredSymbolText, Symbol},
};
pub use worth_relational_contracts::internal_port::query::data::collection_plan::*;

#[derive(Debug)]
pub enum QueryPlanDenial {
    Execution(Cause),
    Unavailable,
    InvalidCursor,
    RelatedCandidateLimit,
    Expression(ExpressionDenial),
}

impl From<Cause> for QueryPlanDenial {
    fn from(cause: Cause) -> Self {
        Self::Execution(cause)
    }
}

impl From<ExpressionDenial> for QueryPlanDenial {
    fn from(denial: ExpressionDenial) -> Self {
        Self::Expression(denial)
    }
}

fn borrowed(denial: RelationalBorrowedRecordReadDenial) -> QueryPlanDenial {
    match denial {
        RelationalBorrowedRecordReadDenial::Execution(cause) => cause.into(),
        RelationalBorrowedRecordReadDenial::ExactBasisRequired => QueryPlanDenial::Unavailable,
    }
}

pub struct RelationalQueryPlanResult {
    rows: OrderedRows,
    pub witness: QueryPlanWitness,
    pub examined_candidates: usize,
    pub field_reads: usize,
    pub adjacency_lists: usize,
    pub relation_reads: usize,
    pub ordering_comparisons: usize,
}

impl RelationalQueryPlanResult {
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &KeysetCursor> {
        self.rows.iter()
    }

    /// Input occurrence of each row, in the same order as `rows()`.
    pub fn positions(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.rows.positions()
    }

    pub fn has_more(&self) -> bool {
        self.rows.has_more
    }

    pub fn next_cursor(&self) -> Option<&KeysetCursor> {
        self.has_more().then(|| self.rows().last()).flatten()
    }
}

type SymbolLookup<'a> = dyn Fn(Symbol) -> Result<Option<StoredSymbolText>, Cause> + 'a;

struct CollectionRead<'a> {
    symbol_text: &'a SymbolLookup<'a>,
    availability: Option<&'a CoupledReadAvailability>,
    projection: VisibilityProjectionView,
    witness: QueryPlanWitness,
    field_reads: usize,
    adjacency_lists: usize,
    relation_reads: usize,
    ordering_comparisons: usize,
}

impl<Snapshot> PinnedQueryPlan<Snapshot> for RelationalQueryPlan<'_> {
    type Output = Result<RelationalQueryPlanResult, QueryPlanDenial>;

    fn execute(
        mut self,
        read: &RelationalPinnedRead<Snapshot>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Self::Output {
        worth_relational_contracts::internal_port::query::data::collection_read_observation::record(
            |work| work.collection_plans += 1,
        );
        let mut answer = None;
        let scope = execution.run_native_with_checkpoint(|context| {
            let mut funding = Funding {
                request: execution,
                context,
                admit: self.admit_work.take(),
            };
            answer = Some(execute(read, &self, &mut funding));
        });
        match (scope, answer) {
            (Ok(_), Some(answer)) => answer,
            (Err(stop), answer) => {
                let cause = Cause::from(stop);
                match answer {
                    Some(Err(denial)) if cause == Cause::NestedStopped => Err(denial),
                    _ => Err(cause.into()),
                }
            }
            (Ok(_), None) => unreachable!("execution ran collection stage"),
        }
    }
}

fn execute<Snapshot>(
    pin: &RelationalPinnedRead<Snapshot>,
    plan: &RelationalQueryPlan<'_>,
    funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
) -> Result<RelationalQueryPlanResult, QueryPlanDenial> {
    funding.work(0)?;
    let request = funding.request;
    let symbol_text = |symbol| pin.with_symbol_text(request, symbol, |text| text.cloned());
    let mut read = CollectionRead {
        projection: pin.project_read(),
        symbol_text: &symbol_text,
        availability: pin
            .coupled_chain_overlay()
            .map(|chain| chain.availability.as_ref()),
        witness: QueryPlanWitness::new(funding)?,
        field_reads: 0,
        adjacency_lists: 0,
        relation_reads: 0,
        ordering_comparisons: 0,
    };
    let mut rows = OrderedRows::new(plan, funding)?;
    let count = plan.scope.related.len();
    let _memo_slots = funding.reserve((count * size_of::<TargetMemo>()) as u64)?;
    let mut memos = Vec::new();
    memos
        .try_reserve_exact(count)
        .map_err(|_| Cause::AllocationFailed)?;
    memos.resize_with(count, TargetMemo::default);
    let edge_fields = EdgeFieldSelection::prepare(pin, &plan.scope, &mut read, funding)?;
    let mut predicates = PredicateState {
        root_constants: None,
        memos,
        edge_fields,
    };
    let anchor = rows.resolve_anchor(&mut read, plan, &mut predicates, funding)?;
    for (position, &entity) in plan.scope.candidates.iter().enumerate() {
        funding.work(1)?;
        if anchor.as_ref().is_some_and(|row| row.key.entity == entity) {
            continue;
        }
        if read.accepts(entity, plan, &mut predicates, funding)? {
            rows.consider(
                &mut read,
                (position, entity),
                plan,
                anchor.as_ref(),
                funding,
            )?;
        }
    }
    rows.finish(&mut read, plan, funding)?;
    read.witness.relation_fields = predicates.edge_fields.into_witnesses();
    Ok(RelationalQueryPlanResult {
        rows,
        witness: read.witness,
        examined_candidates: plan.scope.candidates.len(),
        field_reads: read.field_reads,
        adjacency_lists: read.adjacency_lists,
        relation_reads: read.relation_reads,
        ordering_comparisons: read.ordering_comparisons,
    })
}

struct PredicateState {
    root_constants: Option<expression::BoundConstants>,
    memos: Vec<TargetMemo>,
    edge_fields: EdgeFieldSelection,
}

impl CollectionRead<'_> {
    fn accepts(
        &mut self,
        entity: EntityId,
        plan: &RelationalQueryPlan<'_>,
        state: &mut PredicateState,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<bool, QueryPlanDenial> {
        if !state.edge_fields.accepts(entity, funding)? {
            return Ok(false);
        }
        if !predicate::is_empty(&plan.scope.predicate)
            && !self.matches(
                entity,
                plan.scope.kind,
                &plan.scope.predicate,
                &mut state.root_constants,
                funding,
            )?
        {
            return Ok(false);
        }
        if !plan.scope.related.is_empty() {
            self.witness.entity(entity, plan.scope.kind, funding)?;
        }
        for (predicate, memo) in plan.scope.related.iter().zip(&mut state.memos) {
            if !self.related_matches(entity, predicate, memo, funding)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
