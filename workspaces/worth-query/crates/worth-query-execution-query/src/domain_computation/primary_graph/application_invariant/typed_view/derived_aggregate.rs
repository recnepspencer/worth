use worth_foundational::facade::AggregateDefinitionIdentity;
use worth_relational::facade::{runtime::AggregateRead, schema::NativeMemberKey as Key};

use super::super::WorthQueryInvariantAccessDenial as Denial;
use super::component::aggregate_denial;
use super::{
    WorthQueryApplicationInvariantGraphMember as Member,
    WorthQueryApplicationInvariantReadView as View,
};
use crate::domain_computation::primary_graph::schema_layout::MemberDomainBinding as Domain;

pub(super) enum DerivedAggregate {
    Entity(AggregateRead),
    Projected(AggregateRead<Key>),
}
impl<S> View<'_, S> {
    pub(super) fn derived_aggregate<M>(
        &self,
        definition: AggregateDefinitionIdentity,
        member: &Member<S, M>,
        domain: &Domain,
        missing_projected: impl FnOnce() -> Denial,
    ) -> Result<DerivedAggregate, Denial> {
        let port = self.relations.aggregates();
        match domain {
            Domain::Entity(_) => port
                .of_definition(definition, member.carrier_id())
                .map(DerivedAggregate::Entity),
            Domain::Projected(_) => port
                .of_projected_definition(
                    definition,
                    member
                        .projected_observation()
                        .ok_or_else(missing_projected)?,
                )
                .map(DerivedAggregate::Projected),
        }
        .map_err(aggregate_denial)
    }
}
