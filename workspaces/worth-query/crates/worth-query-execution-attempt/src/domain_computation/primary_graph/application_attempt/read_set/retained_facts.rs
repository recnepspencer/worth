use super::{
    admit_completed_facts, WorthQueryApplicationObservedFact, WorthQueryCompleteApplicationReadSet,
};
use crate::domain_computation::primary_graph::{
    application_attempt::check_request_live,
    application_attempt::retained_decision_facts::StorageControl,
};
use worth_execution::ExecutionAllocationPolicy;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

impl<Schema, Operation, Input, Scope, Phase>
    WorthQueryCompleteApplicationReadSet<Schema, Operation, Input, Scope, Phase>
{
    /// Retains ordinary append order and original backing. Old and new roots
    /// coexist until admission, liveness and authority checks all succeed.
    pub(crate) fn append_completed_facts<Facts>(
        &mut self,
        additional: Facts,
        policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Facts: IntoIterator<Item = WorthQueryApplicationObservedFact>,
        Facts::IntoIter: ExactSizeIterator,
    {
        let additional = additional.into_iter();
        if additional.len() == 0 {
            return Ok(());
        }
        let operation = self.admission.operation();
        let request = self.admission.publication_request();
        check_request_live(request, operation)?;
        let check = || {
            self.admission
                .validate_current_authority()
                .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)
        };
        let tail = admit_completed_facts(
            additional.len(),
            additional,
            policy,
            request,
            operation,
            check,
        )?;
        self.append_completed_fact_payload(tail, policy)
    }

    /// Move a completed native body without deep-copying or reissuing its facts.
    pub(super) fn append_completed_fact_payload(
        &mut self,
        tail: crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
        policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let operation = self.admission.operation();
        let request = self.admission.publication_request();
        check_request_live(request, operation)?;
        let joined = self
            .core
            .facts
            .append_completed(tail, StorageControl::new(policy, Some(request)))
            .map_err(|cause| cause.into_attempt_denial(operation))?;
        let routes = super::super::CompletedFactRoutes::from_facts(
            joined.clone(),
            StorageControl::new(policy, Some(request)),
        )
        .map_err(|cause| cause.into_attempt_denial(operation))?;
        self.admission
            .validate_current_authority()
            .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)?;
        self.core.effect_routes = routes;
        self.core.facts = joined;
        Ok(())
    }
}
