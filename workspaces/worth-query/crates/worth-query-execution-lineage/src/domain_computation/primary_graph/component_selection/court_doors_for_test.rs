//! Exercise component comparison with a body acquired from the Native owner.
use super::*;
use worth_execution::ExecutionRequest;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_relational::facade::{
    identity::KindId, runtime::RelationalPinnedRead, schema::NativeMemberDomain,
    transactions::RelationalExecutionDenialCause as Cause,
};

impl ComponentSelection {
    #[doc(hidden)]
    pub fn from_native_aggregate_for_test(
        execution: &ExecutionRequest<'_, '_>,
        pin: &RelationalPinnedRead,
        body: Arc<AggregateObservation>,
        membership_kind: KindId,
    ) -> Result<Option<Self>, Cause> {
        use worth_relational::facade::schema::AggregateIdentitySource;
        let Ok(registration) = pin.schema().relation_registration(membership_kind) else {
            return Ok(None);
        };
        let Some(identity) = registration.relation_integrity.aggregate_identity.as_ref() else {
            return Ok(None);
        };
        let AggregateIdentitySource::Components { relations } = &identity.source else {
            return Ok(None);
        };
        let Ok(member) = pin.schema().entity_registration(identity.member_kind) else {
            return Ok(None);
        };
        let mut sources = Vec::with_capacity(relations.len());
        for &kind in relations {
            let Ok(source) = pin.schema().relation_registration(kind) else {
                return Ok(None);
            };
            sources.push((Arc::from(source.kind_name.as_str()), kind));
        }
        let description = super::super::schema_layout::ComponentSetDescription {
            member: Arc::from(member.kind_name.as_str()),
            member_domain: NativeMemberDomain::Entity(identity.member_kind),
            member_kind: identity.member_kind,
            membership_kind,
            definition: identity.definition,
            sources: sources.into(),
            source: None,
            carriers: Arc::from([]),
        };
        let Some(layout) = ComponentSetBinding::bind(pin.schema(), description) else {
            return Ok(None);
        };
        let member = body.key().member();
        let graph = CanonicalDigestId::new([1; 32]);
        Self::from_parts(
            ComponentSelectionOrigin::Query {
                binding: ApplicationSchemaBindingIdentity::from_installed_parts(0, 0, graph, graph),
                graph,
            },
            ComponentSelectionKey::new(
                *graph.bytes(),
                layout.definition,
                member,
                ComponentSelectionSubject::Of(member),
            ),
            layout,
            pin.snapshot().clone().into(),
            vec![body],
            Vec::new(),
            super::super::source_facts::SourceFactsAllocation::open(execution)?,
            || execution.consult().map_err(Cause::from),
        )
    }
}
