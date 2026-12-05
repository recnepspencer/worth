//! Compare the successor’s observed facts with the Native retracted image.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::fact::touch_key;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationDecisionFact as Fact;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;

impl super::super::WorthQueryPrimaryGraphProvider {
    /// The local create coordinate of `session`'s original idempotency record.
    pub fn coupled_writer_original_key(
        &self,
        session: WorthQueryProviderSessionView<'_>,
    ) -> String {
        let attempts = self
            .attempts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let attempt = attempts
            .attempt_state(session)
            .expect("actual coupled writer")
            .attempt();
        super::super::idempotency::original_client_key(attempt.idempotency())
    }

    /// The first observed fact that the retracted image cannot account for.
    pub fn coupled_writer_prior_effect(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        session: WorthQueryProviderSessionView<'_>,
        before: &crate::basis::WorthQueryProductBranchLease,
        retracted: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Result<Option<Option<worth_relational::facade::identity::EntityId>>, Denial> {
        use super::candidate_read_support::is_hard_comparison_stop;

        self.graph.with_runtime(execution, |runtime| {
            let snapshot =
                crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot(
                    runtime,
                    before.relational_basis(),
                )
                .map_err(|_| Denial::new(Kind::StorageUnavailable, "successor independence basis"))?;
            let answer = (|| {
                let attempts = self
                    .attempts
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let attempt = attempts
                    .attempt_state(session)
                    .expect("actual successor writer before Native append")
                    .attempt();
                for decision in attempt.facts().values() {
                    let fact = match decision {
                        Fact::Application { fact, .. }
                        | Fact::ObservedSource { fact }
                        | Fact::ApplicationObservedSource { fact, .. } => fact,
                        Fact::Principal(_) | Fact::Authorization { .. } => continue,
                    };
                    match fact.remains_equal_in_image(runtime, execution, &snapshot, Some(retracted)) {
                        Ok(true) => {}
                        Ok(false) => return Ok(Some(touch_key::fact_record(&fact))),
                        Err(cause) if is_hard_comparison_stop(&cause) => return Err(cause),
                        Err(_) => return Ok(Some(touch_key::fact_record(&fact))),
                    }
                }
                Ok(None)
            })();
            crate::relational_snapshot_release::release_query_snapshot(runtime, &snapshot);
            answer
        })
    }
}
