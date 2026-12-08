use std::sync::Arc;

use worth_query_execution::facade::primary_graph::WorthQueryApplicationReadObservation as RetainedRead;

/// Public read-only handle for one exact World product occurrence.
pub struct WorthQueryApplicationReadObservation {
    pub(super) retained: Arc<RetainedRead>,
    blob_hold: Option<Arc<worth_runtime_world::facade::BlobSnapshotHold>>,
}

impl WorthQueryApplicationReadObservation {
    pub(super) const fn new(retained: Arc<RetainedRead>) -> Self {
        Self {
            retained,
            blob_hold: None,
        }
    }

    #[doc(hidden)]
    pub fn bind_blob_snapshot_hold(
        &mut self,
        hold: Option<worth_runtime_world::facade::BlobSnapshotHold>,
    ) {
        self.blob_hold = hold.map(Arc::new);
    }

    pub fn retain_on_branch<Schema>(
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        application: &worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    ) -> Result<
        Self,
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    >
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
    {
        let selected = application.on_branch(branch).select(phase)?;
        Ok(Self::new(selected.retain_application_read()))
    }

    pub fn branch_identity(&self) -> &worth_runtime_world::facade::ProductBranchIdentity {
        self.retained.branch_identity()
    }

    pub fn branch_incarnation(&self) -> worth_runtime_world::facade::ProductBranchIncarnation {
        self.retained.branch_incarnation()
    }

    pub fn reference_generation(
        &self,
    ) -> worth_runtime_world::facade::ProductBranchReferenceGeneration {
        self.retained.reference_generation()
    }

    pub fn selected_commit(&self) -> &worth_runtime_world::facade::CompositeCommitIdentity {
        self.retained.selected_commit()
    }

    /// Exact Relational truth version pinned by this read observation.
    pub fn relational_snapshot_version(
        &self,
    ) -> worth_query_execution::facade::primary_graph::VersionId {
        self.retained.relational_snapshot_version()
    }

    /// Exact Relational history coordinate pinned by this observation.
    pub fn relational_commit_id(
        &self,
    ) -> Option<worth_query_execution::facade::primary_graph::CommitId> {
        self.retained.relational_commit_id()
    }

    /// Retains another read-only lease for this exact product occurrence.
    pub fn retain(&self) -> Self {
        Self {
            retained: Arc::clone(&self.retained),
            blob_hold: self.blob_hold.clone(),
        }
    }

    /// Selects this exact retained product for read-only application queries.
    pub fn select_on<'a, Schema>(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        application: &'a worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<
        worth_query_execution::facade::primary_graph::WorthQuerySelectedProductOperation<
            'a,
            Schema,
        >,
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    >
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
    {
        application.select_application_read_observation(phase, &self.retained)
    }

    /// Begins non-authoritative preview custody from this exact retained
    /// occurrence. The returned session carries no publication authority.
    pub fn begin_preview<Schema, Program>(
        &self,
phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
        application: &worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime<
            Schema,
            Program,
        >,
        request: worth_query_execution::facade::application_installation::WorthQueryApplicationPreviewRequest,
    ) -> Result<
        worth_query_execution::facade::application_installation::WorthQueryApplicationPreviewSession,
        worth_query_execution::facade::application_installation::WorthQueryApplicationPreviewReadmissionDenial,
    >
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
        Program: worth_query_declaration::facade::application_program::ApplicationProgramDefinition<
            Schema,
        >,
{
        application.begin_preview(phase, &self.retained, request)
    }

    pub(super) fn retained_clone(&self) -> Self {
        self.retain()
    }
}
#[cfg(test)]
#[path = "retained_read_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
