//! Borrowed complete physical dependencies, including a managed Source's empty set.
use super::*;
use crate::domain_computation::primary_graph::{
    aggregate_observation::AggregateObservation, component_selection::ComponentSelection,
    structural_walk::StructuralWalkDependencies,
};
use std::sync::Arc;

pub struct FactSource<'a> {
    pub entities: &'a [EntityId],
    pub member_groups: &'a [super::member_groups::WorthQueryObservedMemberGroups],
    pub relation_fields: &'a [crate::domain_computation::primary_graph::application_attempt::fact::relation_field::RelationFieldRevision],
    pub aspects: &'a [WorthQueryObservedFieldRevision],
    pub adjacencies: &'a [WorthQueryObservedAdjacencyRevision],
    pub derived: Option<
        &'a Arc<
            crate::domain_computation::primary_graph::derived_source::DerivedSourceDependencies,
        >,
    >,
    pub indexed_relations: &'a [Arc<crate::domain_computation::primary_graph::source_facts::indexed_relation::IndexedRelationObservation>],
    pub walks: Option<&'a Arc<StructuralWalkDependencies>>,
    pub aggregate: Option<&'a Arc<AggregateObservation>>,
    pub components: Option<&'a Arc<ComponentSelection>>,
}
impl<'a> FactSource<'a> {
    fn row(value: &'a WorthQueryObservedSourceFootprint) -> Self {
        Self {
            entities: &value.entities,
            member_groups: &value.member_groups,
            relation_fields: &value.relation_fields,
            aspects: &value.aspects,
            adjacencies: &value.adjacencies,
            indexed_relations: &[],
            walks: None,
            derived: None,
            aggregate: None,
            components: None,
        }
    }
    fn selection(value: &'a WorthQueryObservedRootSelection) -> Self {
        Self {
            entities: &value.entities,
            member_groups: &[],
            relation_fields: &[],
            aspects: &value.aspects,
            adjacencies: &value.adjacencies,
            indexed_relations: value.indexed_relations(),
            walks: value.walks.as_ref(),
            derived: value.derived.as_ref(),
            aggregate: value.orbit.as_ref().map(|x| &x.aggregate),
            components: value.components.as_ref().map(|x| &x.body),
        }
    }
    pub fn count(&self) -> Option<usize> {
        self.entities
            .len()
            .checked_add(self.member_groups.len())?
            .checked_add(self.aspects.len())?
            .checked_add(self.relation_fields.len())?
            .checked_add(self.adjacencies.len())?
            .checked_add(self.indexed_relations.len())?
            .checked_add(self.walks.map_or(0, |x| x.values().len()))?
            .checked_add(self.derived.map_or(0, |x| x.values().len()))?
            .checked_add(usize::from(self.aggregate.is_some()))?
            .checked_add(usize::from(self.components.is_some()))
    }
}
impl WorthQueryObservedSourceFootprint {
    pub fn fact_count(&self) -> Option<usize> {
        let base = FactSource::row(self).count()?;
        let selected = self.root_selection.as_ref().map_or(Some(0), |selection| {
            FactSource::selection(selection).count()
        })?;
        base.checked_add(selected)?
            .checked_add(self.managed_counts().0)
    }
    pub fn field_count(&self) -> Option<usize> {
        self.aspects
            .len()
            .checked_add(
                self.root_selection
                    .as_ref()
                    .map_or(0, |selection| selection.aspects.len()),
            )?
            .checked_add(self.managed_counts().1)
    }
    fn managed_counts(&self) -> (usize, usize) {
        self.root_selection
            .as_ref()
            .and_then(|selection| selection.managed_index.as_ref())
            .map_or((0, 0), |managed| {
                (
                    managed.dependencies.fact_count,
                    managed.dependencies.field_count,
                )
            })
    }

    pub fn fact_sources(&self) -> impl Iterator<Item = FactSource<'_>> {
        std::iter::once(FactSource::row(self))
            .chain(self.root_selection.iter().map(|x| FactSource::selection(x)))
            .chain(self.managed_meanings().flat_map(|meaning| {
                let source = meaning.footprint();
                std::iter::once(FactSource::row(source)).chain(
                    source
                        .root_selection
                        .iter()
                        .map(|x| FactSource::selection(x)),
                )
            }))
    }
    pub fn managed_meanings(
        &self,
    ) -> impl Iterator<Item = &Arc<source_identity::WorthQueryObservedSourceMeaning>> {
        self.root_selection
            .iter()
            .flat_map(|selection| selection.managed_index.iter())
            .flat_map(|managed| managed.dependencies.meanings())
    }
    pub fn maintained_source(
        &self,
    ) -> Option<
        &Arc<crate::domain_computation::primary_graph::application_attempt::ManagedSourceRead>,
    > {
        self.root_selection
            .as_ref()?
            .managed_index
            .as_ref()?
            .dependencies
            .maintained()
    }
    pub fn source_authorization(
        &self,
    ) -> Option<
        &Arc<
            crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization,
        >,
    > {
        Some(
            &self
                .root_selection
                .as_ref()?
                .managed_index
                .as_ref()?
                .dependencies
                .authorization,
        )
    }
    pub fn validate_selections(
        &self,
        layout: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout,
        poll: &impl Fn(&str) -> Result<(), WorthQuerySourceExpectationDenial>,
    ) -> Result<(), WorthQuerySourceExpectationDenial> {
        for selection in self.root_selection.iter().chain(
            self.managed_meanings()
                .flat_map(|m| m.footprint().root_selection.iter()),
        ) {
            poll("source selection")?;
            selection.validate_walks(layout, poll)?;
        }
        Ok(())
    }
}
