//! Every outbox row one branch can see, with the branch that committed it.
use super::*;
use worth_foundational::facade::ContractValidatedAspectValueView;
use worth_query_execution_contracts::facade::WorthQueryCommittedDispatchOutboxReadDenial as Denial;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::history::BranchId;

impl WorthQueryPrimaryGraphProvider {
    /// The co-committed rows visible at `basis`, in the order they were written.
    pub fn branch_dispatch_rows(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<Vec<(BranchId, WorthQueryDispatchOutboxRestoredFields)>, Denial> {
        let layout = self.graph.layout_ref().provider_dispatch_outbox().clone();
        let required = required_fields(&layout)?;
        let aspect = layout.correlation_locator.aspect().aspect_key().clone();
        self.graph.with_runtime(execution, |runtime| {
            let outboxes = runtime
                .read_truth()
                .project_observation(&basis.observation())
                .map_err(|_| Denial::ExactCommitUnavailable)?
                .bounded_entities_of_kind(execution, layout.entity_kind, usize::MAX)
                .map_err(|cause| {
                    Denial::ReadExecution(
                        super::super::relational_execution_denial::relational_execution_kind(
                            cause, None,
                        ),
                    )
                })?
                .map_err(|_| Denial::Malformed)?;
            let mut rows = Vec::with_capacity(outboxes.records().len());
            for row in outboxes.records() {
                let state = row
                    .authoritative_aspect_state
                    .as_ref()
                    .and_then(|state| state.get(&aspect))
                    .ok_or(Denial::Malformed)?;
                let ContractValidatedAspectValueView::Struct(values) = state.view() else {
                    return Err(Denial::Malformed);
                };
                let fields = required
                    .iter()
                    .map(|key| values.get(key).cloned())
                    .collect::<Option<Vec<_>>>()
                    .ok_or(Denial::Malformed)?;
                let commit = runtime
                    .history()
                    .immutable_commit_receipt_for_version(row.created_at_version)
                    .ok_or(Denial::NotAuthoritative)?;
                rows.push((
                    row.created_at_version,
                    commit.branch_id,
                    decode_fields(fields)?,
                ));
            }
            rows.sort_by_key(|(version, _, _)| *version);
            Ok(rows
                .into_iter()
                .map(|(_, branch, fields)| (branch, fields))
                .collect())
        })
    }
}
