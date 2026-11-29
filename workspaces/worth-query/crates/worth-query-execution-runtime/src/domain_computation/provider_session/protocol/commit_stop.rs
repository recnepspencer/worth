use super::{
    WorthQueryProviderSessionFailure, WorthQueryProviderSessionProtocolCounters,
    WorthQueryProviderSessionProtocolStage,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryProviderSessionCommitDeferred {
    kind: WorthQueryProviderSessionCommitDeferredKind,
    stage: WorthQueryProviderSessionProtocolStage,
    detail: String,
    counters: WorthQueryProviderSessionProtocolCounters,
    prerequisite_denial: Option<crate::ports::OpaquePrerequisiteDenial>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryProviderSessionCommitDeferredKind {
    RelationalDeferred(worth_relational::facade::mvcc::RelationalPublicationDeferred),
    SourceCurrentnessRaced(worth_relational::facade::mvcc::CompanionCellEditStop),
    RequiredPrerequisitePending(crate::ports::OpaquePrerequisiteDenialKind),
}

impl WorthQueryProviderSessionCommitDeferred {
    pub fn new(
        kind: WorthQueryProviderSessionCommitDeferredKind,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            prerequisite_denial: None,
            stage: WorthQueryProviderSessionProtocolStage::Commit,
            detail: detail.into(),
            counters: WorthQueryProviderSessionProtocolCounters::default(),
        }
    }

    pub fn required_prerequisite_opaque(
        kind: crate::ports::OpaquePrerequisiteDenialKind,
        denial: crate::ports::OpaquePrerequisiteDenial,
        detail: impl Into<String>,
    ) -> Self {
        let mut deferred = Self::new(
            WorthQueryProviderSessionCommitDeferredKind::RequiredPrerequisitePending(kind),
            detail,
        );
        deferred.prerequisite_denial = Some(denial);
        deferred
    }

    pub fn into_prerequisite_denial_opaque(self) -> Option<crate::ports::OpaquePrerequisiteDenial> {
        self.prerequisite_denial
    }

    pub fn kind(&self) -> WorthQueryProviderSessionCommitDeferredKind {
        self.kind.clone()
    }

    pub const fn stage(&self) -> WorthQueryProviderSessionProtocolStage {
        self.stage
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub const fn counters(&self) -> WorthQueryProviderSessionProtocolCounters {
        self.counters
    }

    pub fn at_stage(
        mut self,
        stage: WorthQueryProviderSessionProtocolStage,
        counters: WorthQueryProviderSessionProtocolCounters,
    ) -> Self {
        self.stage = stage;
        self.counters = counters;
        self
    }
}

#[derive(Debug)]
pub enum WorthQueryProviderSessionCommitStop {
    ProductStale(crate::domain_computation::WorthQueryProductStaleApplication),
    ProductUnpublished(crate::ports::OpaqueProductPublicationOutcome),
    ProductPreparationPending(crate::ports::OpaqueProductPublicationOutcome),
    ProductPreparationRefused(crate::ports::OpaqueProductPublicationOutcome),

    NoEffect(worth_runtime_world::facade::NoEffectCompositePublication),
    PreEffectDenied(WorthQueryProviderSessionFailure),
    Denied(WorthQueryProviderSessionFailure),
    Deferred(WorthQueryProviderSessionCommitDeferred),
    ControlStopped(super::WorthQueryProviderSessionCommitControlStopped),
}

impl From<WorthQueryProviderSessionFailure> for WorthQueryProviderSessionCommitStop {
    fn from(failure: WorthQueryProviderSessionFailure) -> Self {
        Self::Denied(failure)
    }
}

mod court_doors_for_test;

impl std::fmt::Display for WorthQueryProviderSessionCommitStop {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ProductStale(_) => "The product application basis is stale.",
            Self::ProductUnpublished(_) => "The product application remains unpublished.",
            Self::ProductPreparationPending(_) => "Product preparation is pending.",
            Self::ProductPreparationRefused(_) => "Product preparation was refused.",
            Self::NoEffect(_) => "No product publication effect occurred.",
            Self::PreEffectDenied(_) => "The provider commit was refused before effect.",
            Self::Denied(_) => "The provider commit was refused.",
            Self::Deferred(_) => "The provider commit was deferred.",
            Self::ControlStopped(_) => "Request control stopped the provider commit.",
        })
    }
}

impl std::error::Error for WorthQueryProviderSessionCommitStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PreEffectDenied(cause) => Some(cause),
            Self::Denied(cause) => Some(cause),
            Self::Deferred(cause) => Some(cause),
            Self::ControlStopped(cause) => Some(cause),
            Self::ProductStale(..)
            | Self::ProductUnpublished(..)
            | Self::ProductPreparationPending(..)
            | Self::ProductPreparationRefused(..)
            | Self::NoEffect(..) => None,
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryProviderSessionCommitDeferred, denial => {
    use WorthQueryProviderSessionCommitDeferredKind as Kind;
    use worth_execution::report::{Disposition, RetryHint};
    use worth_query_admission::query_denial_description as describe;
    use worth_query_execution_contracts::facade::RelationalCommitStop;

    match &denial.kind {
        Kind::RelationalDeferred(cause) => describe!(
            "query.runtime.provider_session_commit_deferred", from &RelationalCommitStop::Deferred(*cause),
            "Relational deferred the provider session commit.",
        ),
        Kind::SourceCurrentnessRaced(_) => describe!(
            "query.runtime.provider_session_commit_deferred", Conflict,
            "Source currentness changed during the provider session commit.",
        ).with_disposition(Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Kind::RequiredPrerequisitePending(_) => describe!(
            "query.runtime.provider_session_commit_deferred", Unavailable,
            "A prerequisite for the provider session commit is pending.",
        ),
    }
});

impl std::error::Error for WorthQueryProviderSessionCommitDeferred {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        use worth_relational::facade::mvcc::{
            CompanionPreflightStop, RelationalPublicationDeferred,
        };
        match &self.kind {
            WorthQueryProviderSessionCommitDeferredKind::RelationalDeferred(
                RelationalPublicationDeferred::CompanionPreflight(
                    CompanionPreflightStop::Execution(cause),
                ),
            ) => Some(cause),
            _ => self
                .prerequisite_denial
                .as_ref()
                .map(|cause| cause as &dyn std::error::Error),
        }
    }
}
