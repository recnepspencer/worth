#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryGraphReadPlanReviewDenialKind {
    RequiredAsyncMaterialization,
    RequiredAccessCapabilityRegistration,
    RequiredPersistentIndex,
    UnsupportedGraphIndexSupport,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryGraphReadPlanReviewDenial {
    kind: WorthQueryGraphReadPlanReviewDenialKind,
}

impl WorthQueryGraphReadPlanReviewDenial {
    pub(super) const fn new(kind: WorthQueryGraphReadPlanReviewDenialKind) -> Self {
        Self { kind }
    }

    pub const fn kind(&self) -> WorthQueryGraphReadPlanReviewDenialKind {
        self.kind
    }

    pub const fn as_str(&self) -> &'static str {
        match self.kind {
            WorthQueryGraphReadPlanReviewDenialKind::RequiredAsyncMaterialization => {
                "required_async_materialization"
            }
            WorthQueryGraphReadPlanReviewDenialKind::RequiredAccessCapabilityRegistration => {
                "required_access_capability_registration"
            }
            WorthQueryGraphReadPlanReviewDenialKind::RequiredPersistentIndex => {
                "required_persistent_index"
            }
            WorthQueryGraphReadPlanReviewDenialKind::UnsupportedGraphIndexSupport => {
                "unsupported_graph_index_support"
            }
        }
    }
}

crate::query_denial_report!(WorthQueryGraphReadPlanReviewDenial, denial => {
    denial.kind.report_description()
});

impl std::error::Error for WorthQueryGraphReadPlanReviewDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.kind)
    }
}

crate::query_denial_report!(WorthQueryGraphReadPlanReviewDenialKind, denial => {
    use crate::query_denial_description as describe;
    match denial {
        Self::RequiredAsyncMaterialization => describe!(
            "query.admission.graph_read_plan_review",
            Unavailable,
            "The graph read requires asynchronous materialization.",
        ),
        Self::RequiredAccessCapabilityRegistration => describe!(
            "query.admission.graph_read_plan_review",
            Unavailable,
            "The graph read requires a registered access capability.",
        ),
        Self::RequiredPersistentIndex => describe!(
            "query.admission.graph_read_plan_review",
            Unavailable,
            "The graph read requires an installed persistent index.",
        ),
        Self::UnsupportedGraphIndexSupport => describe!(
            "query.admission.graph_read_plan_review",
            InvalidInput,
            "The graph read does not support the requested index.",
        ),
    }
});

impl std::error::Error for WorthQueryGraphReadPlanReviewDenialKind {}
