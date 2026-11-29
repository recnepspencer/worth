//! Preview creation and custody-preserving adoption over the selected Home.

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::{
    WorthQueryProductBranch, WorthQueryProductBranchCloseReceipt,
    WorthQueryProductBranchCreationRecovery,
};

use crate::application_home::{
    PreviewMode, WorthQueryPreviewAdoptFailure, WorthQueryPreviewDiscardDenial,
    WorthQueryPreviewDiscardFailure, WorthQueryPreviewFork, WorthQueryPreviewForkDenial,
};

use super::HomeBranches;

impl<'home, Schema: ApplicationSchema, Program> HomeBranches<'home, Schema, Program> {
    pub fn fork_preview(
        &self,
        label: impl Into<String>,
        mode: PreviewMode,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryPreviewFork<'home, Schema>, WorthQueryPreviewForkDenial> {
        self.home.fork_preview_with_scope(label, mode, scope)
    }

    pub fn continue_preview(
        &self,
        label: impl Into<String>,
        mode: PreviewMode,
        recovery: WorthQueryProductBranchCreationRecovery,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryPreviewFork<'home, Schema>, WorthQueryPreviewForkDenial> {
        self.home
            .continue_preview_recovery(label, mode, recovery, scope)
    }

    pub fn discard_preview(
        &self,
        preview: WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryPreviewDiscardFailure<'home, Schema>>
    {
        preview.discard(self.home)
    }

    pub fn adopt_preview(
        &self,
        preview: WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<WorthQueryProductBranch, WorthQueryPreviewAdoptFailure<'home, Schema>> {
        self.home.adopt_preview(preview)
    }

    /// Close a replaced or otherwise inactive branch under Home completion.
    pub fn close_branch(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryPreviewDiscardDenial> {
        self.home.close_branch(branch)
    }
}
