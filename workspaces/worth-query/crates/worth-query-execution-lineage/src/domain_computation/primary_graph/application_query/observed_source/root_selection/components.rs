//! Original Native cohorts and their whole-slot query meaning, never a member cache.
use super::*;
use crate::domain_computation::primary_graph::component_selection::{
    ComponentAggregateBodies, ComponentSelection,
};
use std::sync::Arc;
use worth_query_declaration::facade::application_query::ApplicationQueryComponentMeaning;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeclaredComponentSelection {
    pub meaning: Arc<ApplicationQueryComponentMeaning>,
    pub body: Arc<ComponentSelection>,
    pub binding: ApplicationSchemaBindingIdentity,
}
impl DeclaredComponentSelection {
    pub fn append_descriptor(&self, digest: &mut Sha256) {
        digest.update(b"declared-components:v1");
        self.meaning.visit_canonical_parts(|key, value| {
            crate::domain_computation::primary_graph::source_facts::encode_text(digest, key);
            crate::domain_computation::primary_graph::source_facts::encode_text(digest, value);
        });
        digest.update(self.body.commitment());
    }
    pub fn matches_rows(&self, rows: impl IntoIterator<Item = EntityId>) -> bool {
        match self.body.aggregate_bodies() {
            ComponentAggregateBodies::Physical(aggregates) => aggregates
                .iter()
                .flat_map(|aggregate| aggregate.native().members())
                .eq(rows),
            ComponentAggregateBodies::Derived(aggregates) => aggregates
                .iter()
                .flat_map(|aggregate| aggregate.native().members().map(|key| key.carrier()))
                .eq(rows),
        }
    }
}
