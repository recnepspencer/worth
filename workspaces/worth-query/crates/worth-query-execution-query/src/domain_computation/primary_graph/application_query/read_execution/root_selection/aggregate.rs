//! Query interruption and acquired identity work surround the original Native read.
use super::super::interruption::NativeReadInterruption;
use super::*;
use crate::domain_computation::primary_graph::aggregate_observation::{
    AggregateObservation, AggregateQuery,
};
use std::sync::Arc;
use worth_relational::facade::runtime::PinnedAggregateReadDenialKind;
pub fn read(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalPinnedRead,
    work: &mut RootSelectionWork<'_>,
    query: AggregateQuery<'_>,
    interruption: &NativeReadInterruption<'_, '_>,
) -> Result<Arc<AggregateObservation>, WorthQueryApplicationReadExecutionDenial> {
    let subject = query.subject;
    work.checkpoint(subject)?;
    let control = || interruption.checkpoint();
    let selected = AggregateObservation::read(
        runtime,
        execution,
        AggregateQuery {
            control: Some(&control),
            ..query
        },
    );
    accept(selected, work, subject, interruption)
}

pub(super) fn accept<Member>(
    selected: Result<
        Arc<AggregateObservation<Member>>,
        worth_relational::facade::runtime::PinnedAggregateReadDenial,
    >,
    work: &mut RootSelectionWork<'_>,
    subject: &str,
    interruption: &NativeReadInterruption<'_, '_>,
) -> Result<Arc<AggregateObservation<Member>>, WorthQueryApplicationReadExecutionDenial> {
    let (units, reads) = match &selected {
        Ok(body) => (body.native().work_units(), body.native().reads()),
        Err(stop) => (stop.work, stop.reads),
    };
    let charged = usize::try_from(units)
        .map_err(|_| {
            read_execution_denial(
                WorthQueryApplicationReadExecutionDenialKind::WorkLimitExceeded,
                subject,
            )
        })
        .and_then(|units| {
            work.charge_native_source(
                reads.source.adjacency_lists,
                reads.source.relation_records,
                reads.source.entity_records,
                units,
                subject,
            )
        });
    if let Some(stop) = interruption.denial() {
        return Err(stop);
    }
    charged?;
    selected.map_err(|stop| match stop.kind {
        PinnedAggregateReadDenialKind::Read(cause) => {
            super::super::denial::relational_read_denial(cause, subject)
        }
        PinnedAggregateReadDenialKind::WorkLimitExceeded => read_execution_denial(
            WorthQueryApplicationReadExecutionDenialKind::WorkLimitExceeded,
            subject,
        ),
        _ => super::path_union::traversal_denial(subject),
    })
}
