//! Exact aggregate projection for an applied overlay or a cold snapshot.
use crate::branch::visibility::materialization::read_records::{
    projection::view::VisibilityProjectionView,
    read_footprint,
    reader::truth_adjacency::{
        AdjacencyTruthReadLimitExceeded, BoundedAdjacencyTruthRead,
        BoundedAdjacencyTruthReadFieldsPort as _,
    },
};
use crate::contracts::execution::denial_cause::RelationalExecutionDenialCause;
use crate::contracts::identity::data::{EntityId, KindId};
use crate::contracts::indexes::data::incoming_relation_aggregate::{
    IncomingRelationAggregate, IncomingRelationAggregateDenial as Denial,
    IncomingRelationAggregateOp as Op, IncomingRelationAggregateState as State,
};
use worth_execution::ExecutionRequest;

pub struct IncomingRelationSumScan<'a> {
    pub adjacency: &'a VisibilityProjectionView,
    pub relation: KindId,
    pub target: EntityId,
    pub maximum_work_units: Option<usize>,
}

#[derive(Default)]
pub struct IncomingRelationSumScanWork {
    pub units: usize,
    pub incoming_rows: usize,
    pub adjacency_lists: usize,
    pub relation_records: usize,
    pub field_records: usize,
}

/// A source field read from the projection overlay selected by the caller.
/// The callback owns the read's request funding and original read authority.
pub enum IncomingRelationSumField {
    MissingRecord,
    MissingScalar,
    Signed(i64),
}

impl IncomingRelationSumScan<'_> {
    pub fn read(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        mut field: impl FnMut(
            EntityId,
        )
            -> Result<IncomingRelationSumField, RelationalExecutionDenialCause>,
    ) -> (
        Result<IncomingRelationAggregate, Denial>,
        IncomingRelationSumScanWork,
    ) {
        let mut work = IncomingRelationSumScanWork::default();
        let result = self.scan(execution, &mut work, &mut field);
        (result, work)
    }

    fn scan(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        work: &mut IncomingRelationSumScanWork,
        field: &mut impl FnMut(
            EntityId,
        )
            -> Result<IncomingRelationSumField, RelationalExecutionDenialCause>,
    ) -> Result<IncomingRelationAggregate, Denial> {
        let incoming = self
            .adjacency
            .bounded_incoming_relations_of_kind(
                execution,
                self.target,
                self.relation,
                self.remaining(work),
            )
            .map_err(Denial::Execution)?;
        let incoming = record_adjacency(incoming, work, true)?.into_records();
        let _incoming_funding = execution
            .reserve_retained_memory(read_footprint::relations(&incoming))
            .map_err(|stop| Denial::Execution(stop.into()))?;
        let mut summary = State::default();
        for edge in incoming {
            let outgoing = self
                .adjacency
                .bounded_outgoing_relations_of_kind(
                    execution,
                    edge.source,
                    self.relation,
                    self.remaining(work),
                )
                .map_err(Denial::Execution)?;
            let outgoing = record_adjacency(outgoing, work, false)?;
            if outgoing.owner_records().as_slice() != std::slice::from_ref(&edge) {
                return Err(Denial::AmbiguousSourceRelation);
            }
            drop(outgoing);
            if self.remaining(work) == Some(0) {
                return Err(Denial::ProjectionWorkLimit);
            }
            work.units = work
                .units
                .checked_add(1)
                .ok_or(Denial::ProjectionWorkLimit)?;
            match field(edge.source).map_err(Denial::Execution)? {
                IncomingRelationSumField::Signed(value) => {
                    work.field_records += 1;
                    summary
                        .push_signed(value)
                        .ok_or(Denial::SourceCountOverflow)?;
                }
                IncomingRelationSumField::MissingScalar => {
                    work.field_records += 1;
                    summary.invalid = 1;
                }
                IncomingRelationSumField::MissingRecord => summary.invalid = 1,
            }
        }
        summary.evaluate(Op::SumI64)
    }

    fn remaining(&self, work: &IncomingRelationSumScanWork) -> Option<usize> {
        self.maximum_work_units.map(|maximum| maximum - work.units)
    }
}

fn record_adjacency(
    read: Result<BoundedAdjacencyTruthRead, AdjacencyTruthReadLimitExceeded>,
    work: &mut IncomingRelationSumScanWork,
    incoming: bool,
) -> Result<BoundedAdjacencyTruthRead, Denial> {
    let (units, rows) = match &read {
        Ok(read) => (read.work_units(), read.relation_records_examined()),
        Err(limit) => (
            limit.consumed_work_units(),
            limit.relation_records_examined(),
        ),
    };
    work.units = work
        .units
        .checked_add(units)
        .ok_or(Denial::ProjectionWorkLimit)?;
    work.adjacency_lists += 1;
    work.relation_records += rows;
    if incoming {
        work.incoming_rows = rows;
    }
    read.map_err(|_| Denial::ProjectionWorkLimit)
}
