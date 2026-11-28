//! Inspect a logical cohort and its physical support from one Native read.
use super::*;
use crate::domain_computation::primary_graph::{
    aggregate_observation::AggregateObservation,
    invariant_projection::WorthQueryInvariantGraphComponent as Component,
};
use worth_query_declaration::facade::application_schema::ApplicationComponentSetRef;
use worth_relational::facade::{
    runtime::RelationalPinnedReadAdmissionDenial, schema::NativeMemberKey,
};

impl<S: ApplicationSchema> Reader<'_, S> {
    /// Read a complete logical component under this installation-owned projection.
    /// The answer retains genuine source and aggregate custody, without issuing
    /// operation decision facts or admitting a different projection's selectors.
    pub fn graph_component_of<Set, R, M>(
        &mut self,
        set: ApplicationComponentSetRef<S, Set, M>,
        relation: ApplicationDerivedRelationRef<S, R, M, M>,
        member: &Member<S, M>,
    ) -> Result<Component<S, Set, M>, Denial> {
        let denied = || Denial::new(Kind::ForeignIdentity, set.name());
        let (from, to) = self.projection_member_domains(relation)?;
        if from != to {
            return Err(denied());
        }
        member.check(self, &from)?;
        let installed = self.layout;
        let layout = installed
            .component_set(set.name())
            .ok_or_else(|| Denial::new(Kind::ComponentSetNotInstalled, set.name()))?;
        let source = installed
            .derived_relation(relation.name())
            .ok_or_else(denied)?;
        if layout.source.as_ref() != Some(&source.handle)
            || layout.member.as_ref() != set.member_selector().name()
            || installed.member_binding(set.member_selector()).as_ref() != Some(&from)
        {
            return Err(denied());
        }
        let allocation =
            crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation::open(
                self.execution,
            )
            .map_err(|cause| self.walk_stop(cause, set.name()))?;
        let pin = self
            .native
            .pin(self.snapshot, self.execution)
            .map_err(|cause| match cause {
                RelationalPinnedReadAdmissionDenial::Request(stop) => {
                    self.walk_stop(stop, set.name())
                }
                _ => Denial::new(Kind::EndpointUnavailable, set.name()),
            })?;
        let execution = *self.execution;
        let captured = execution.run_native_with_checkpoint(|context| {
            if !layout
                .matches_native_definition(&pin, || AggregateObservation::checkpoint(context))
                .map_err(|cause| self.walk_stop(cause, set.name()))?
            {
                return Err(denied());
            }
            storage::aggregate::<NativeMemberKey>(&execution, &allocation, set.name())
                .map_err(|cause| self.walk_stop(cause, set.name()))?;
            let aggregate = self.read_member_aggregate_identity(
                &pin,
                layout.member_kind,
                layout.definition,
                member.key.clone(),
                set.name(),
                &allocation,
            )?;
            self.admit_aggregate_entities(&aggregate, context, set.name())?;
            let mut members = storage::vector(&execution, &allocation, aggregate.native().len())
                .map_err(|cause| self.walk_stop(cause, set.name()))?;
            for key in aggregate.native().members() {
                AggregateObservation::checkpoint(context)
                    .map_err(|cause| self.walk_stop(cause, set.name()))?;
                members.push(Member::from_aggregate(
                    self,
                    key,
                    &from,
                    &aggregate,
                    &allocation,
                )?);
            }
            AggregateObservation::checkpoint(context)
                .map_err(|cause| self.walk_stop(cause, set.name()))?;
            Ok(Component::from_projection(
                members,
                aggregate,
                self.binding_identity.clone(),
                allocation,
            ))
        });
        match captured {
            Ok((answer, _)) => answer,
            Err(stop) => Err(self.walk_stop(stop.into(), set.name())),
        }
    }
}
