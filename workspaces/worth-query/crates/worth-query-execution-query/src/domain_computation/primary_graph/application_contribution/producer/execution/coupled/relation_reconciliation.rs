//! The fresh operation's unlink declarations name its complete relation sets.
use super::{denial, ProducerExecutionStop, WorthQueryOutputDemandDenialKind};
use crate::domain_computation::primary_graph::output_reuse;
use worth_query_installation::facade::WorthQueryOperationTouchScope as Touch;
use worth_relational::facade::{
    identity::KindId,
    mvcc::{RelationalCoupledProducerPosture, RequiredOutputPublication},
    transactions::WorkerIntentBatch,
};

pub(super) fn replace(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    touches: &[Touch],
    publication: &RelationalCoupledProducerPosture,
    batch: &mut WorkerIntentBatch,
    resolve_kind: impl Fn(&str) -> Option<KindId>,
) -> Result<(), ProducerExecutionStop> {
    let RelationalCoupledProducerPosture::Publication(RequiredOutputPublication::Preserve {
        predecessor,
        ..
    }) = publication
    else {
        return Ok(());
    };
    let kinds = touches
        .iter()
        .filter_map(|touch| match touch {
            Touch::UnlinkRelation(relation) => Some(relation.relation()),
            _ => None,
        })
        .map(|name| {
            resolve_kind(name).ok_or_else(|| {
                denial(
                    WorthQueryOutputDemandDenialKind::ForeignSource,
                    name.to_owned(),
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    predecessor
        .replace_owned_relation_sets(execution, &kinds, batch)
        .map_err(|cause| {
            denial(
                output_reuse::read_denial(cause.into()).kind(),
                "fresh output relation replacement",
            )
            .into()
        })
}
