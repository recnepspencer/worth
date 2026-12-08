//! Previews held by an owner of the Home itself, such as a modal gesture.
use std::sync::OnceLock;

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution::facade::product::{
    WorthQueryDetachedExpectedProductBranch, WorthQueryProductBranch,
    WorthQueryProductBranchReadIdentity,
};
use worth_runtime_bridge::facade::BridgePreviewSessionHandle;

use super::{
    bind_bridge_handle, PreviewMode, WorthQueryApplicationHome, WorthQueryPreviewFork,
    WorthQueryPreviewForkDenial,
};

/// A preview whose owner holds the Home itself across calls. It resumes only
/// on the Home that created it.
pub(crate) struct DetachedPreviewFork<Schema> {
    label: String,
    mode: PreviewMode,
    named_gesture: bool,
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
            named_gesture: self.named_gesture,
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

    pub(crate) fn is_named_gesture(&self) -> bool {
        self.named_gesture
    }

    /// [`WorthQueryPreviewFork::bridge_handle_on`] for a held fork.
    pub(crate) fn bridge_handle_on(
        &self,
        graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<&BridgePreviewSessionHandle, WorthQueryPreviewForkDenial> {
        bind_bridge_handle(&self.handle, graph, self.branch(), &self.label)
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
            named_gesture,
            handle,
            expected,
            source,
            _schema,
        } = self;
        match expected.resume(home.graph_runtime()) {
            Ok(expected) => Ok(WorthQueryPreviewFork {
                label,
                mode,
                named_gesture,
                handle,
                expected,
            }),
            Err(expected) => Err(Self {
                label,
                mode,
                named_gesture,
                handle,
                expected,
                source,
                _schema,
            }),
        }
    }
}
