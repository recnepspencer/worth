//! Read accepted output records from both the durable obligation fold and
//! checkpoint prerequisites still carried by original output demands.
use crate::domain_computation::primary_graph::query_obligations::{
    history::QueryObligationHistory, QueryAcceptedOutputRecord, QueryObligationDenial as Denial,
};

pub(super) fn read(
    history: &QueryObligationHistory,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<Vec<QueryAcceptedOutputRecord>, Denial> {
    let mut records = history
        .accepted_outputs()
        .into_iter()
        .map(|row| history.open_accepted_output(execution, row))
        .collect::<Result<Vec<_>, _>>()?;
    for (commit, branch, payload) in history.output_checkpoint_prerequisites() {
        let checkpoint =
            crate::domain_computation::primary_graph::application_checkpoint::accepted_output::decode(&payload, execution)
                .map_err(|_| Denial::MalformedFrame)?;
        records.push(QueryAcceptedOutputRecord {
            commit,
            branch,
            producer: checkpoint.producer.as_ref().clone(),
            scope: (
                checkpoint.scope.partition_id(),
                checkpoint.scope.local_slot(),
                checkpoint.scope.generation(),
            ),
            partition: checkpoint.source_partition,
            payload,
        });
    }
    Ok(records)
}
