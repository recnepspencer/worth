//! The actual installed origin describes an observation; admission remains at each caller.
use super::*;
use worth_query_installation::facade::{
    ApplicationSchemaBindingIdentity, WorthQueryInstalledGraphReadContract,
};
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComponentSelectionOrigin {
    Operation(WorthQueryOperationComponentReadScope),
    Derived(WorthQueryOperationComponentReadScope),
    Query {
        binding: ApplicationSchemaBindingIdentity,
        graph: worth_foundational_identities::facade::CanonicalDigestId,
    },
}
impl ComponentSelection {
    /// Retain a complete projected census acquired through the installed query.
    pub fn from_projected_query(
        installed: &WorthQueryInstalledGraphReadContract,
        binding: &ApplicationSchemaBindingIdentity,
        graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
        root: EntityId,
        source: SnapshotHandle,
        aggregates: Vec<
            Arc<AggregateObservation<worth_relational::facade::schema::NativeMemberKey>>,
        >,
        facts: Vec<SourceFacts>,
        allocation: Arc<super::super::source_facts::SourceFactsAllocation>,
        mut poll: impl FnMut() -> Result<
            (),
            worth_relational::facade::transactions::RelationalExecutionDenialCause,
        >,
    ) -> Result<Option<Self>, worth_relational::facade::transactions::RelationalExecutionDenialCause>
    {
        use worth_query_declaration::facade::application_query::ApplicationQueryComponentSelection;
        use worth_relational::facade::schema::NativeMemberDomain;
        let Some(meaning) = installed.component_selection() else {
            return Ok(None);
        };
        let Some(layout) = graph.component_set(meaning.set()) else {
            return Ok(None);
        };
        if meaning.member() != layout.member.as_ref()
            || meaning.selection() != ApplicationQueryComponentSelection::Census
            || !matches!(&layout.member_domain, NativeMemberDomain::Projected { .. })
        {
            return Ok(None);
        }
        let source: ProjectionReadOrigin = source.into();
        for body in &aggregates {
            poll()?;
            if body.source() != &source || body.native().definition() != layout.definition {
                return Ok(None);
            }
        }
        let key = ComponentSelectionKey::for_query(
            installed,
            layout.definition,
            root,
            ComponentSelectionSubject::Census,
        );
        let commitment = commitment::derive_members(&key, &aggregates, &facts, poll)?;
        Ok(Some(Self {
            key,
            origin: ComponentSelectionOrigin::Query {
                binding: binding.clone(),
                graph: *installed.digest(),
            },
            layout: layout.clone(),
            source,
            aggregates: ComponentAggregateBodies::Derived(aggregates),
            facts,
            allocation,
            commitment,
        }))
    }

    pub fn from_query(
        installed: &WorthQueryInstalledGraphReadContract,
        binding: &ApplicationSchemaBindingIdentity,
        graph: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
        root: EntityId,
        source: SnapshotHandle,
        subject: ComponentSelectionSubject,
        aggregates: Vec<Arc<AggregateObservation>>,
        facts: Vec<SourceFacts>,
        allocation: Arc<super::super::source_facts::SourceFactsAllocation>,
        poll: impl FnMut() -> Result<
            (),
            worth_relational::facade::transactions::RelationalExecutionDenialCause,
        >,
    ) -> Result<Option<Self>, worth_relational::facade::transactions::RelationalExecutionDenialCause>
    {
        let Some(meaning) = installed.component_selection() else {
            return Ok(None);
        };
        let Some(layout) = graph.component_set(meaning.set()) else {
            return Ok(None);
        };
        if meaning.member() != layout.member.as_ref() {
            return Ok(None);
        }
        let origin = ComponentSelectionOrigin::Query {
            binding: binding.clone(),
            graph: *installed.digest(),
        };
        let key = ComponentSelectionKey::for_query(installed, layout.definition, root, subject);
        Self::from_parts(
            origin,
            key,
            layout.clone(),
            source.into(),
            aggregates,
            facts,
            allocation,
            poll,
        )
    }
    pub fn has_query_origin(&self, binding: &ApplicationSchemaBindingIdentity) -> bool {
        matches!(&self.origin,ComponentSelectionOrigin::Query{binding:installed,..} if installed==binding)
    }
}
