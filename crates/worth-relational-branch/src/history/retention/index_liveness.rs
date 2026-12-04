//! Exact registered reader custody for one derived generation's canonical basis.

use crate::history::data::BranchId;
use crate::identity::data::VersionId;
use crate::schema::data::SchemaVersionId;

impl super::RelationalBranchRetentionOwner {
    /// Work follows physical roots and canonical aliases of this exact basis
    /// and, for a global generation, their actual branch bindings.
    pub fn index_basis_is_held(
        &self,
        version: VersionId,
        schema: SchemaVersionId,
        branch: Option<&BranchId>,
    ) -> bool {
        self.inner
            .retired_root_locators
            .any_at_basis(version, schema, |key, generation| {
                self.inner
                    .index_retention_roots_examined
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let roots = self.inner.read_retired_roots();
                let Some(retired) = roots
                    .get(&key)
                    .filter(|entry| entry.generation == generation && entry.retired)
                else {
                    return false;
                };
                let root = &retired.root;
                if root.commit_receipt().map(|receipt| receipt.version_id) != Some(version)
                    || root.schema_authority().schema_version() != schema
                {
                    return false;
                }
                // The inventory gate protects the bindings we borrow. Never
                // wait on a lane under it: a busy lane stays eligible for
                // another custody check on the next retirement cycle.
                let held = |binding: &super::RelationalBranchRetentionBinding| {
                    binding.try_has_root_obligation(root.id()) != Some(false)
                };
                held(&retired.historical_binding)
                    || match branch {
                        Some(branch) => retired.branch_bindings.get(branch).is_some_and(held),
                        None => retired.branch_bindings.values().any(held),
                    }
            })
    }
}
