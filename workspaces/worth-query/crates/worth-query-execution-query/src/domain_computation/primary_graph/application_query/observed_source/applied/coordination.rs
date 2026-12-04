use super::*;
use crate::domain_computation::primary_graph::application_query::read_execution::applied_source;
use crate::domain_computation::primary_graph::application_query::read_execution::read_plan::ReadPlan;
use crate::domain_computation::primary_graph::application_query::read_execution::ReadInterruption;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::source_read_equivalence::SourceReadEquivalence;
use crate::domain_computation::primary_graph::value_decode::ValueDecodeState;
use applied_source::AppliedSourceReadStop as Stop;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::runtime::RelationalPinnedRead;
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn project_applied_source_plan<B, Projected>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        reader: &super::super::super::output_source_observation::SourceQueryReaderAccess<'_, Schema>,
        plan: super::super::super::output_source_observation::SourceReadPlan<'_, Schema, B>,
        before: &RelationalPinnedRead,
        candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        assembly: &worth_relational::facade::mvcc::RelationalAuthoredCoupledCandidate<'_>,
        native: &mut super::super::super::ApplicationQueryNativeAccess<'_>,
    ) -> Result<AppliedQuerySource<B::Query, Projected>, super::super::super::SourceQueryObservationStop>
    where
        B: worth_query_declaration::facade::application_query::ApplicationQueryBinding<Schema>,
        <<B as worth_query_declaration::facade::application_query::ApplicationQueryBinding<Schema>>::ResultBinding as worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding>::Value:
            super::super::super::WorthQueryApplicationProjection<Schema, B::Query>,
        Projected: super::super::super::WorthQueryApplicationProjection<Schema, B::Query>,
{
        use super::super::super::{
            authorized_read::execute_selected_authorized_body_with_native_access,
            one_shot::map_selected_read_stop, SourceQueryObservationStop as SourceStop,
        };
        let query_name = plan.query.name();
        let (projected, managed, proof) = if plan
            .query
            .read_family_binding()
            .planning_contract()
            .managed_index_selection()
            .is_some()
        {
            let (projected, support, proof) =
                super::super::super::managed_index::applied_read::project::<Schema, B, Projected>(
                    execution, reader, &plan, before, candidate, assembly, native,
                )?;
            (projected, Some(support), proof)
        } else {
            let (projected, _, proof) = execute_selected_authorized_body_with_native_access(
                execution,
                self,
                &plan,
                native,
                |_, layout, admitted| {
                    Ok(applied_source::read_applied_source::<
                        Schema,
                        B::Query,
                        Projected,
                    >(
                        execution,
                        &ValueDecodeState::new(self.installed_schema.value_bindings().clone()),
                        candidate,
                        layout,
                        &ReadPlan::of(admitted),
                        ReadInterruption::Query(admitted.controls.request_scope()),
                    ))
                },
            )
            .map_err(|cause| SourceStop::Read(map_selected_read_stop(cause, query_name)))?;
            (
                projected.map_err(|cause| cause.into_source_query_stop(query_name))?,
                None,
                proof,
            )
        };
        self.retain_applied_source_plan::<B, Projected>(
            execution, plan, projected, managed, proof, candidate,
        )
    }

    pub(super) fn retain_applied_source_plan<B, Projected>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: super::super::super::output_source_observation::SourceReadPlan<'_, Schema, B>,
        projected: applied_source::AppliedSourceProjection<Projected>,
        managed: Option<
            std::sync::Arc<
                super::super::super::managed_index::applied_read::AppliedManagedSourceSupport,
            >,
        >,
        proof: crate::domain_computation::provider_session::WorthQuerySessionGraphReadProof,
        candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<
        AppliedQuerySource<B::Query, Projected>,
        super::super::super::SourceQueryObservationStop,
    >
    where
        B: worth_query_declaration::facade::application_query::ApplicationQueryBinding<Schema>,
    {
        let request = plan.controls.request_scope();
        let query_name = plan.query.name();
        let query = *plan.query.identity().as_bytes();
        let parameters = *plan.parameters.identity().bytes();
        let mut comparisons = SourceReadEquivalence::default();
        let control = || {
            match request.interruption() {
            None => Ok(()),
            Some(worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption::Cancelled) => Err(Cause::Cancelled),
            Some(worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption::DeadlineExceeded) => Err(Cause::DeadlineElapsed),
        }
        };
        let meaning = self
            .source_meanings()
            .intern_applied_compared(
                &query,
                &parameters,
                projected.footprint,
                plan.security_product.observation(),
                &projected.identity,
                &mut |left, right| {
                    super::super::comparison::equal(
                        left,
                        right,
                        &mut comparisons,
                        execution,
                        &control,
                    )
                },
            )
            .map_err(|cause| Stop::Native(cause).into_source_query_stop(query_name))?
            .ok_or_else(|| {
                Stop::Native(Cause::ExpectedIdentitiesNotCanonical)
                    .into_source_query_stop(query_name)
            })?;
        let graph = self
            .primary_graph()
            .ok_or(super::super::super::SourceQueryObservationStop::ForeignClosure)?;
        let facts = fact_conversion::applied_facts(
            meaning.footprint(),
            graph.layout_ref(),
            query_name,
            fact_conversion::SourceFactExpansionControl::in_request(*execution, Some(request)),
        )?;
        let allocation =
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation::open(
                execution,
            )
            .map_err(|cause| {
                super::super::super::SourceQueryObservationStop::Read(
                    super::super::super::WorthQueryAdmittedOneShotStop::Admission(
                        worth_relational::facade::mvcc::CompanionPreflightStop::Execution(cause),
                    ),
                )
            })?;
        let admission = |cause| {
            super::super::super::SourceQueryObservationStop::Read(
                super::super::super::WorthQueryAdmittedOneShotStop::Admission(cause),
            )
        };
        let authorization = crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization::retain_applied_query(
            execution, &proof, plan.query.binding_observation().cloned().ok_or(super::super::super::SourceQueryObservationStop::ForeignClosure)?,
            query, plan.principal.principal_entity_id(), plan.scope.entity_id(), candidate.candidate_identity(),
            plan.authorization, &self.authorization, &allocation,
        ).map_err(admission)?;
        let closure = super::super::super::SourceQueryReadClosure::retain_applied(
            execution,
            self,
            proof,
            authorization,
            candidate,
            facts,
        )
        .map_err(admission)?;
        Ok(AppliedQuerySource {
            value: projected.value,
            candidate: projected.identity,
            model_root: plan.scope.entity_id(),
            query,
            runtime_authority: plan.runtime_authority.as_u64(),
            schema_binding: self.installed_schema.binding_identity(),
            admitted_parameters: plan.parameters,
            parameters,
            meaning,
            managed,
            closure,
            marker: PhantomData,
        })
    }
}
