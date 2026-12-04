//! Application-owned deferred commit evidence.

/// Evidence that a commit attempt stopped at a capacity or prerequisite boundary, carried
/// by the `Deferred` commit outcome.
///
/// Nothing was committed. The [`kind`](Self::kind) names the boundary that
/// deferred publication; retry when that boundary can admit the attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationCommitDeferred {
    kind: WorthQueryApplicationCommitDeferredKind,
    stage: crate::domain_computation::provider_session::WorthQueryProviderSessionProtocolStage,
    detail: String,
    counters:
        crate::domain_computation::provider_session::WorthQueryProviderSessionProtocolCounters,
    prerequisite_denial:
        Option<crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial>,
}

/// The limit that deferred a commit attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationCommitDeferredKind {
    /// A required native publication companion deferred the attempt.
    RelationalDeferred(worth_relational::facade::mvcc::RelationalPublicationDeferred),
    /// Source marking changed during exact same-image revalidation; retry the commit.
    SourceCurrentnessRaced(worth_relational::facade::mvcc::CompanionCellEditStop),
    /// Required upstream custody or its bounded preparation is unavailable.
    RequiredPrerequisitePending(
        crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind,
    ),
}

impl From<crate::domain_computation::provider_session::WorthQueryProviderSessionCommitDeferredKind>
    for WorthQueryApplicationCommitDeferredKind
{
    fn from(
        kind: crate::domain_computation::provider_session::WorthQueryProviderSessionCommitDeferredKind,
    ) -> Self {
        use crate::domain_computation::provider_session::WorthQueryProviderSessionCommitDeferredKind as Provider;
        match kind {
            Provider::RelationalDeferred(deferred) => Self::RelationalDeferred(deferred),
            Provider::SourceCurrentnessRaced(stop) => Self::SourceCurrentnessRaced(stop),
            Provider::RequiredPrerequisitePending(kind) => Self::RequiredPrerequisitePending(
                kind
                    .downcast::<crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind>()
                    .map_or(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand, |kind| *kind),
            ),
        }
    }
}

impl WorthQueryApplicationCommitDeferred {
    pub fn from_provider_session(
        deferred: crate::domain_computation::provider_session::WorthQueryProviderSessionCommitDeferred,
    ) -> Self {
        Self {
            kind: deferred.kind().into(),
            stage: deferred.stage(),
            detail: deferred.detail().to_owned(),
            counters: deferred.counters(),
            prerequisite_denial: deferred.into_prerequisite_denial_opaque().map(|denial| {
                use crate::domain_computation::primary_graph::{
                    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
                };
                denial
                    .downcast::<WorthQueryOutputDemandDenial>()
                    .map_or_else(
                        |_| {
                            WorthQueryOutputDemandDenial::new(
                                WorthQueryOutputDemandDenialKind::ForeignDemand,
                                "provider commit prerequisite",
                            )
                        },
                        |denial| *denial,
                    )
            }),
        }
    }

    pub fn into_prerequisite_denial(
        mut self,
    ) -> Result<crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial, Self> {
        self.prerequisite_denial.take().ok_or(self)
    }

    pub fn kind(&self) -> WorthQueryApplicationCommitDeferredKind {
        self.kind.clone()
    }

    pub const fn stage(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryProviderSessionProtocolStage {
        self.stage
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub const fn counters(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryProviderSessionProtocolCounters
    {
        self.counters
    }
}

mod court_doors_for_test;
