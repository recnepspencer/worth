//! Interpret a gesture edit's touch graph against the installed feature family.
use std::collections::BTreeSet;
use worth_query_declaration::facade::{
    application_program::FeatureDependsOn,
    application_schema::fragment::{Entity, Relation},
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::{history::CommitId, identity::EntityId};

use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommittedChanges;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    /// Resolves the exact touched records through the installed feature family.
    pub fn feature_edit_touches<F: FeatureDependsOn<S>>(
        &self,
        after: Option<CommitId>,
        changes: &WorthQueryApplicationCommittedChanges,
    ) -> Option<BTreeSet<EntityId>> {
        let graph = self.inner().runtime.primary_graph()?;
        let layout = graph.layout_ref();
        let feature = layout.entity_kind(F::Feature::NAME)?;
        let dependency = layout.relation(F::DependsOn::NAME)?.kind;
        changes.feature_touches(after, feature, dependency)
    }
}
