//! Previews held by an owner of the Home itself, such as a modal gesture.
use std::sync::OnceLock;

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::{
    WorthQueryDetachedExpectedProductBranch, WorthQueryProductBranch,
    WorthQueryProductBranchReadIdentity,
};
use worth_runtime_bridge::facade::BridgePreviewSessionHandle;

use super::{PreviewMode, WorthQueryApplicationHome, WorthQueryPreviewFork};

/// A preview whose owner holds the Home itself across calls. It resumes only
/// on the Home that created it.
pub(crate) struct DetachedPreviewFork<Schema> {
    label: String,
    mode: PreviewMode,
    handle: OnceLock<BridgePreviewSessionHandle>,
    expected: WorthQueryDetachedExpectedProductBranch,
    source: WorthQueryProductBranchReadIdentity,
    _schema: std::marker::PhantomData<fn() -> Schema>,
}

impl<'home, Schema: ApplicationSchema> WorthQueryPreviewFork<'home, Schema> {
    pub(crate) fn detach(self) -> DetachedPreviewFork<Schema> {
        let source = self.expected.expected_source();
        DetachedPreviewFork {
            label: self.label,
            mode: self.mode,
            handle: self.handle,
            expected: self.expected.detach(),
            source,
            _schema: std::marker::PhantomData,
        }
    }
}

impl<Schema: ApplicationSchema> DetachedPreviewFork<Schema> {
    pub(crate) fn branch(&self) -> WorthQueryProductBranch {
        self.expected.branch()
    }

    pub(crate) fn expected_source(&self) -> &WorthQueryProductBranchReadIdentity {
        &self.source
    }

    pub(crate) fn resume<Program>(
        self,
        home: &WorthQueryApplicationHome<Schema, Program>,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, Self> {
        let Self {
            label,
            mode,
            handle,
            expected,
            source,
            _schema,
        } = self;
        match expected.resume(home.graph_runtime()) {
            Ok(expected) => Ok(WorthQueryPreviewFork {
                label,
                mode,
                handle,
                expected,
            }),
            Err(expected) => Err(Self {
                label,
                mode,
                handle,
                expected,
                source,
                _schema,
            }),
        }
    }
}
