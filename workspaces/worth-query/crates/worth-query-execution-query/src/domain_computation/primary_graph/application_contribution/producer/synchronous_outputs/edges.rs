//! The sealed declared topology dispatches discovery; it never supplies children.
use super::*;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationDependentOutputConnection, WorthQueryApplicationProjection,
};
use worth_query_declaration::facade::{
    application_program::{ApplicationConnectionShape, ApplicationOutputEdge},
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationStructuredValueBinding,
};
type Binding<S, C> = <C as ApplicationConnectionShape<S>>::Binding;
type Discovery<S, C> =
    <Binding<S, C> as WorthQueryApplicationDependentOutputConnection<S>>::Discovery;
type QueryBinding<S, C> = <Discovery<S, C> as ApplicationQueryIntent<S>>::Binding;
type Row<S,C> = <<QueryBinding<S,C> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Child<S, C> = <Binding<S, C> as WorthQueryApplicationDependentOutputConnection<S>>::Demand;
impl<C, E> sealed::Edges for ApplicationOutputEdge<C, E> {}
impl<S, D, C, E> SynchronousOutputEdges<S, D> for ApplicationOutputEdge<C, E>
where
    S: ApplicationSchema,
    D: WorthQueryApplicationOutputDemand<S>,
    C: ApplicationConnectionShape<S>,
    Binding<S, C>: WorthQueryApplicationDependentOutputConnection<S, RootDemand = D>,
    Child<S, C>: Clone + Send,
    E: SynchronousOutputEdges<S, Child<S, C>> + 'static,
    <QueryBinding<S, C> as ApplicationQueryBinding<S>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            S,
            <QueryBinding<S, C> as ApplicationQueryBinding<S>>::PrincipalIdentity,
        >,
    Row<S, C>: WorthQueryApplicationProjection<
        S,
        <QueryBinding<S, C> as ApplicationQueryBinding<S>>::Query,
    >,
    source::SourceInput<S, Child<S, C>>:
        ApplicationQueryIntent<S, Binding = source::Source<S, Child<S, C>>>,
    <source::Source<S, Child<S, C>> as ApplicationQueryBinding<S>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            S,
            <source::Source<S, Child<S, C>> as ApplicationQueryBinding<S>>::PrincipalIdentity,
        >,
{
    fn has_static_continuation() -> bool {
        true
    }
    fn occurrence_families(visit: &mut impl FnMut(std::any::TypeId)) {
        E::occurrence_families(visit);
    }
    fn declared_families(
        parent: std::any::TypeId,
        visit: &mut impl FnMut(std::any::TypeId, std::any::TypeId),
    ) {
        let child = crate::equality_type_id::EqualityTypeId::of::<
            <Child<S, C> as WorthQueryApplicationOutputDemand<S>>::OutputFamily,
        >()
        .into_external();
        visit(parent, child);
        E::declared_families(child, visit);
    }
    fn assemble(
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        parent: &AppliedOutputParent,
        demand: &D,
        next: &mut SynchronousOutputWave<S>,
    ) -> Result<(), SynchronousOutputFailure> {
        let connection =
            <Binding<S, C> as WorthQueryApplicationDependentOutputConnection<S>>::IDENTITY;
        let refused = |cause| {
            SynchronousOutputFailure(CoupledSourceReadStop::from(
                super::super::WorthQueryOutputDemandDenial::discovery_connection_denied(
                    connection, cause,
                ),
            ))
        };
        context.checkpoint(connection)?;
        let intent = Binding::<S, C>::discovery_from_root(demand).map_err(refused)?;
        let discovered = context
            .discover::<QueryBinding<S, C>>(candidate, parent, intent)
            .map_err(SynchronousOutputFailure)?;
        let children = Binding::<S, C>::demands_from_discovery(&discovered).map_err(refused)?;
        for child in children {
            context.checkpoint(connection)?;
            capture::schedule::<S, Child<S, C>, E>(
                context,
                candidate,
                next,
                connection,
                C::declaration(),
                child,
            )?;
        }
        Ok(())
    }
}
impl<L, R> sealed::Edges for (L, R) {}
impl<S, D, L, R> SynchronousOutputEdges<S, D> for (L, R)
where
    S: ApplicationSchema,
    D: WorthQueryApplicationOutputDemand<S>,
    L: SynchronousOutputEdges<S, D>,
    R: SynchronousOutputEdges<S, D>,
{
    fn occurrence_context(
        family: std::any::TypeId,
    ) -> Result<Option<std::any::TypeId>, SynchronousOutputFailure> {
        match (
            L::occurrence_context(family)?,
            R::occurrence_context(family)?,
        ) {
            (Some(left), Some(right)) if left != right => Err(occurrences::refusal(
                "required occurrence",
                "overlapping incomplete components",
            )),
            (Some(component), _) | (_, Some(component)) => Ok(Some(component)),
            _ => Ok(None),
        }
    }
    fn has_static_continuation() -> bool {
        L::has_static_continuation() || R::has_static_continuation()
    }
    fn occurrence_families(visit: &mut impl FnMut(std::any::TypeId)) {
        L::occurrence_families(visit);
        R::occurrence_families(visit);
    }
    fn prerequisites(
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        source: worth_relational::facade::identity::EntityId,
        demand: &D,
        inputs: &PrerequisiteInputs<'_>,
        next: &mut SynchronousOutputWave<S>,
    ) -> Result<(), SynchronousOutputFailure> {
        L::prerequisites(context, candidate, pin, source, demand, inputs, next)?;
        R::prerequisites(context, candidate, pin, source, demand, inputs, next)
    }
    fn declared_families(
        parent: std::any::TypeId,
        visit: &mut impl FnMut(std::any::TypeId, std::any::TypeId),
    ) {
        L::declared_families(parent, visit);
        R::declared_families(parent, visit);
    }
    fn assemble(
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        parent: &AppliedOutputParent,
        demand: &D,
        next: &mut SynchronousOutputWave<S>,
    ) -> Result<(), SynchronousOutputFailure> {
        L::assemble(context, candidate, parent, demand, next)?;
        R::assemble(context, candidate, parent, demand, next)
    }
    fn assemble_static(
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        parent: &AppliedOutputParent,
        demand: &D,
        next: &mut SynchronousOutputWave<S>,
    ) -> Result<(), SynchronousOutputFailure> {
        L::assemble_static(context, candidate, parent, demand, next)?;
        R::assemble_static(context, candidate, parent, demand, next)
    }
    fn assemble_occurrences(
        context: &SynchronousOutputAssembly<'_, '_, '_, '_, S>,
        candidate: &RelationalAuthoredCoupledCandidate<'_>,
        parent: &AppliedOutputParent,
        demand: &D,
        next: &mut SynchronousOutputWave<S>,
    ) -> Result<(), SynchronousOutputFailure> {
        L::assemble_occurrences(context, candidate, parent, demand, next)?;
        R::assemble_occurrences(context, candidate, parent, demand, next)
    }
}
