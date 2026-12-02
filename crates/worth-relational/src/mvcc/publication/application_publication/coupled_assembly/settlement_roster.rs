//! Admit the exact authored source roster before a settlement runs any writer.
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis,
};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::settlement_body;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
use worth_relational_contracts::internal_port::transactions::data::outcomes::{
    plan_artifacts::MergedCommitPlan,
    transaction_commit_error::{TransactionCommitError, origin_denial},
};
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess as _;

pub(super) fn validate(
    execution: &ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    commands: &MergedCommitPlan,
    sources: &[EntityId],
) -> Result<(), TransactionCommitError> {
    let mismatch =
        || origin_denial("settlement source roster differs from the canonical body's writes");
    execution
        .run_native_with_checkpoint(|context| {
            let touches = settlement_body::touches(context, &commands.merged_intents)?;
            let root = basis.root_read();
            let expected = settlement_body::sources(
                touches,
                |relation| -> Result<_, TransactionCommitError> {
                    basis
                        .demand_head_partition(execution, relation.partition_id)
                        .map_err(super::custody::execution_stop)?;
                    let endpoints = root
                        .get_current_partition(relation.partition_id)
                        .and_then(|partition| partition.relation_arena().get(&relation))
                        .filter(|record| record.is_live())
                        .and_then(|record| {
                            record
                                .extra()
                                .endpoints
                                .as_ref()
                                .map(|edge| [edge.source, edge.target])
                        })
                        .ok_or_else(mismatch)?;
                    Ok(endpoints)
                },
            )?;
            if !expected.into_iter().eq(sources.iter().copied()) {
                return Err(mismatch());
            }
            Ok(())
        })
        .map_err(super::custody::execution_stop)?
        .0
}
