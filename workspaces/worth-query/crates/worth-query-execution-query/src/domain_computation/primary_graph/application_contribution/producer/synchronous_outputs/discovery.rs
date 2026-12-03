//! Discovery reads actual appended output through the ordinary C-query owner.
use super::*;
use crate::domain_computation::primary_graph::application_query::output_source_observation::SourceQueryObservationStop;
use crate::domain_computation::primary_graph::{
    application_query::AppliedQuerySupport, provider::CandidateReadSupport,
};
use crate::domain_computation::primary_graph::{
    application_query::{ApplicationQueryNativeAccess, SourceQueryReaderAccess},
    WorthQueryApplicationProjection,
};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryCardinality, ApplicationQueryIntent,
        ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationStructuredValueBinding,
};
type Row<S, B> =
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
impl<S: ApplicationSchema> SynchronousOutputAssembly<'_, '_, '_, '_, S> {
    pub fn discover<B>(
        &self,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        parent: &AppliedOutputParent,
        intent: B::Input,
    ) -> Result<Row<S, B>, CoupledSourceReadStop>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        Row<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        self.discover_as_at::<B, Row<S, B>>(candidate, &parent.pin, parent.source(), intent, |s| {
            CandidateReadSupport::Query(Box::new(s))
        })
    }
    pub fn discover_outgoing<B>(
        &self,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        parent: &AppliedOutputParent,
        intent: B::Input,
    ) -> Result<Vec<Row<S, B>>, CoupledSourceReadStop>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        Row<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        self.discover_rows_at::<B, Row<S, B>>(
            candidate,
            &parent.pin,
            parent.source(),
            intent,
            |s| CandidateReadSupport::Outgoing(Box::new(s)),
        )
    }
    pub fn discover_authored<B>(
        &self,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        source: &AppliedAuthoredDiscovery,
        intent: B::Input,
    ) -> Result<Row<S, B>, CoupledSourceReadStop>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        Row<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        self.discover_as_at::<B, Row<S, B>>(candidate, &source.pin, source.source, intent, |s| {
            CandidateReadSupport::Query(Box::new(s))
        })
    }
    fn discover_as_at<B, V>(
        &self,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        subject: worth_relational::facade::identity::EntityId,
        intent: B::Input,
        retain: fn(AppliedQuerySupport) -> CandidateReadSupport,
    ) -> Result<V, CoupledSourceReadStop>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        V: WorthQueryApplicationProjection<S, B::Query>,
        Row<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        self.discover_at::<B, V>(candidate, pin, subject, intent, retain, false)
            .map(|mut values| values.pop().expect("single discovery row"))
    }

    pub fn discover_rows_at<B, V>(
        &self,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        subject: worth_relational::facade::identity::EntityId,
        intent: B::Input,
        retain: fn(AppliedQuerySupport) -> CandidateReadSupport,
    ) -> Result<Vec<V>, CoupledSourceReadStop>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        V: WorthQueryApplicationProjection<S, B::Query>,
        Row<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        self.discover_at::<B, V>(candidate, pin, subject, intent, retain, true)
    }

    fn discover_at<B, V>(
        &self,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        subject: worth_relational::facade::identity::EntityId,
        intent: B::Input,
        retain: fn(AppliedQuerySupport) -> CandidateReadSupport,
        result_set: bool,
    ) -> Result<Vec<V>, CoupledSourceReadStop>
    where
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationQueryIntent<S, Binding = B>,
        B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
        V: WorthQueryApplicationProjection<S, B::Query>,
        Row<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        let runtime = self.owner.application;
        let external = self.owner.principal.ok_or_else(|| {
            super::super::WorthQueryOutputDemandDenial::new(
                super::super::WorthQueryOutputDemandDenialKind::ForeignSource,
                format!(
                    "{}: current principal unavailable for discovery",
                    B::IDENTITY
                ),
            )
        })?;
        let selected = runtime
            .on_branch(self.owner.before.product_branch())
            .select_with_request(self.execution)
            .map_err(|cause| {
                super::super::WorthQueryOutputDemandDenial::product_selection(cause, B::IDENTITY)
            })?;
        let shared = selected
            .prepare_shared_query_basis()
            .map_err(|(_, cause)| {
                let stop = SourceQueryObservationStop::Read(
                    crate::domain_computation::primary_graph::application_query::WorthQueryAdmittedOneShotStop::Admission(cause),
                );
                super::super::execution::denial::selected_source_read_denied(B::IDENTITY, stop)
            })?;
        let reader =
            SourceQueryReaderAccess::ordinary(runtime, &shared, external, self.owner.request);
        reader
            .with_applied_plan::<B, _, SourceQueryObservationStop>(
                self.execution,
                intent,
                self.before,
                pin,
                &mut ApplicationQueryNativeAccess::acquire(),
                |plan, native| {
                    let contract = plan.query.read_family_binding().planning_contract();
                    if result_set
                        && contract.managed_index_selection().is_none()
                        && (!contract.root_paths().is_empty()
                            || contract.cardinality() != ApplicationQueryCardinality::ExactlyOne)
                    {
                        let (values, support) = runtime.project_applied_discovery::<B, V>(
                            self.execution,
                            plan,
                            pin,
                            native,
                        )?;
                        self.owner
                            .retain_discovery_support(self.execution, subject, retain(support))
                            .map_err(SourceQueryObservationStop::CurrentControl)?;
                        return Ok(values);
                    }
                    let source = runtime.project_applied_source_plan::<B, V>(
                        self.execution,
                        &reader,
                        plan,
                        self.before,
                        pin,
                        candidate,
                        native,
                    )?;
                    let support = source
                        .retain_candidate_support(
                            runtime,
                            self.execution,
                            self.owner.request,
                            B::IDENTITY,
                            pin,
                        )
                        .map_err(SourceQueryObservationStop::SourceFacts)?;
                    self.owner
                        .retain_discovery_support(self.execution, subject, retain(support))
                        .map_err(SourceQueryObservationStop::CurrentControl)?;
                    Ok(vec![source.value])
                },
            )
            .map_err(|cause| {
                super::super::execution::denial::selected_source_read_denied(B::IDENTITY, cause)
                    .into()
            })
    }
}
