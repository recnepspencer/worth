//! Move-only owner evidence for one performed source publication.

pub struct WorthQueryPreparedRequiredOutputSource {
    pub(crate) runtime_authority: u64,
    pub(crate) source_commit: worth_runtime_world::facade::CompositeCommitIdentity,
    pub(crate) product_occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
    pub(crate) owner: super::application_output_demand::WorthQueryOutputDemandRegistry,
}

impl Drop for WorthQueryPreparedRequiredOutputSource {
    fn drop(&mut self) {
        self.owner.release_prepared_token(&self.source_commit);
    }
}

impl WorthQueryPreparedRequiredOutputSource {
    pub fn from_parts(
        runtime_authority: u64,
        source_commit: worth_runtime_world::facade::CompositeCommitIdentity,
        product_occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
        owner: super::application_output_demand::WorthQueryOutputDemandRegistry,
    ) -> Self {
        Self {
            runtime_authority,
            source_commit,
            product_occurrence,
            owner,
        }
    }

    pub fn runtime_authority(&self) -> u64 {
        self.runtime_authority
    }

    pub fn source_commit(&self) -> &worth_runtime_world::facade::CompositeCommitIdentity {
        &self.source_commit
    }

    pub fn product_occurrence(&self) -> worth_runtime_world::facade::ProductBranchIncarnation {
        self.product_occurrence
    }
}
