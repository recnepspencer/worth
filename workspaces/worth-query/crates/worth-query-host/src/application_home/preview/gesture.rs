//! Preview creation for modal workspace gestures.
use super::{creation, PreviewMode, WorthQueryPreviewFork};
use crate::application_home::WorthQueryApplicationHome;
use crate::session::workspace::SessionWorkspaceDenial;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    product::{WorthQueryProductBranch, WorthQueryWorkspaceGestureFork},
};

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Fork a gesture from `branch`'s exact current head.
    pub(crate) fn fork_workspace_gesture(
        &self,
        label: String,
        branch: WorthQueryProductBranch,
        scope: &WorthQueryRequestScope,
        lease: &worth_execution::ExecutionResourceLease,
        admit: impl FnOnce(&WorthQueryAdvancementPhase<'_>) -> Result<(), SessionWorkspaceDenial>,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, SessionWorkspaceDenial> {
        let mode = PreviewMode::RelationalOnly;
        let expected = creation::fork_expected_from_branch(
            self,
            branch,
            scope,
            lease,
            None,
            mode,
            Some(WorthQueryWorkspaceGestureFork),
            admit,
        )?;
        Ok(WorthQueryPreviewFork::new(label, mode, expected))
    }
}
