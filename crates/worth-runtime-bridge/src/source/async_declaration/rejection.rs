use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAsyncSourceDeclarationRejectionKind {
    SignalDeclarationRejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncSourceDeclarationRejection {
    signal_cause: Option<Box<worth_signal::facade::SignalError>>,
    kind: BridgeAsyncSourceDeclarationRejectionKind,
    detail: Arc<str>,
}

impl BridgeAsyncSourceDeclarationRejection {
    pub fn new(
        kind: BridgeAsyncSourceDeclarationRejectionKind,
        detail: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            signal_cause: None,
            kind,
            detail: detail.into(),
        }
    }

    pub(crate) fn from_signal(cause: worth_signal::facade::SignalError) -> Self {
        let mut rejection = Self::new(
            BridgeAsyncSourceDeclarationRejectionKind::SignalDeclarationRejected,
            cause.to_string(),
        );
        rejection.signal_cause = Some(Box::new(cause));
        rejection
    }

    pub fn kind(&self) -> BridgeAsyncSourceDeclarationRejectionKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        self.detail.as_ref()
    }
}

mod report;
