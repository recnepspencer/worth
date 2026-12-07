//! The Home's global revision, as its cross-branch invariants read it.
use super::GlobalQueryApplication;
use std::sync::Arc;
use worth_query_execution_query::facade::primary_graph::cross_branch::{
    GlobalCrossBranchReads, GlobalField,
};

impl<S> GlobalQueryApplication<S> {
    pub fn cross_branch_reads(&self) -> Arc<GlobalCrossBranchReads> {
        let fields = self
            .installation
            .layout
            .all_fields()
            .filter_map(|(entity, field)| {
                let layout = &self.installation.layout;
                let global = GlobalField {
                    locator: field.locator.clone(),
                    kind: layout.entity_kind(entity)?,
                    index: layout.equality_selector_index(entity, field.aspect, field.field),
                };
                let key = (
                    entity.to_owned(),
                    field.aspect.to_owned(),
                    field.field.to_owned(),
                );
                Some((key, global))
            })
            .collect();
        GlobalCrossBranchReads::new(
            &self.world,
            fields,
            crate::domain_computation::primary_graph::index_maintenance_budget::ordinary_index_maintenance_budget(),
        )
    }
}

