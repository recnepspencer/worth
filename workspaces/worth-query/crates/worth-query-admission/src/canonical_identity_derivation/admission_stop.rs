use worth_foundational::facade::{
    CanonicalBasisConstructionDenial, CanonicalDigestDerivationDenial,
};

/// Canonical requirement preparation preserves semantic denial independently
/// of the caller's resource refusal. No prepared requirement set escapes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorthQueryCanonicalIdentityStop<Stop> {
    Derivation(CanonicalDigestDerivationDenial),
    Construction(CanonicalBasisConstructionDenial),
    Admission(Stop),
    Preparation {
        cause: Stop,
        context: super::WorthQueryCanonicalIdentityPreparationContext,
    },
    AccountingOverflow,
    AllocationUnavailable,
    AllocationFailed(std::collections::TryReserveError),
    UnsupportedSortImplementation(worth_foundational::facade::CanonicalSortImplementationDenial),
}

impl<Stop> From<crate::graph_read_access::AdmittedDigestTextStop<Stop>>
    for WorthQueryCanonicalIdentityStop<Stop>
{
    fn from(stop: crate::graph_read_access::AdmittedDigestTextStop<Stop>) -> Self {
        match stop {
            crate::graph_read_access::AdmittedDigestTextStop::Admission(stop) => {
                Self::Admission(stop)
            }
            crate::graph_read_access::AdmittedDigestTextStop::AccountingOverflow => {
                Self::AccountingOverflow
            }
        }
    }
}

impl<Stop> From<worth_foundational::facade::CanonicalDigestAdmissionStop<Self>>
    for WorthQueryCanonicalIdentityStop<Stop>
{
    fn from(stop: worth_foundational::facade::CanonicalDigestAdmissionStop<Self>) -> Self {
        use worth_foundational::facade::CanonicalDigestAdmissionStop;
        match stop {
            CanonicalDigestAdmissionStop::Derivation(denial) => Self::Derivation(denial),
            CanonicalDigestAdmissionStop::Resource(stop) => stop,
            CanonicalDigestAdmissionStop::AccountingOverflow => Self::AccountingOverflow,
            CanonicalDigestAdmissionStop::AllocationUnavailable => Self::AllocationUnavailable,
        }
    }
}

impl<Stop> From<worth_foundational::facade::CanonicalBasisPreparationStop<Self>>
    for WorthQueryCanonicalIdentityStop<Stop>
{
    fn from(stop: worth_foundational::facade::CanonicalBasisPreparationStop<Self>) -> Self {
        use worth_foundational::facade::CanonicalBasisPreparationStop;
        match stop {
            CanonicalBasisPreparationStop::Construction(denial) => Self::Construction(denial),
            CanonicalBasisPreparationStop::Resource { cause, quote } => {
                cause.with_canonical_quote(quote)
            }
            CanonicalBasisPreparationStop::AccountingOverflow => Self::AccountingOverflow,
            CanonicalBasisPreparationStop::UnsupportedSortImplementation(cause) => {
                Self::UnsupportedSortImplementation(cause)
            }
        }
    }
}

impl<Stop> WorthQueryCanonicalIdentityStop<Stop> {
    pub(crate) fn with_preparation_stage(
        self,
        stage: super::WorthQueryCanonicalIdentityPreparationStage,
    ) -> Self {
        self.with_context(|context| {
            context.identity.get_or_insert(stage);
        })
    }

    fn with_canonical_quote(
        self,
        quote: worth_foundational::facade::CanonicalBasisPreparationQuote,
    ) -> Self {
        self.with_context(|context| {
            context.quote.get_or_insert(quote);
        })
    }

    fn with_context(
        self,
        update: impl FnOnce(&mut super::WorthQueryCanonicalIdentityPreparationContext),
    ) -> Self {
        let (cause, mut context) = match self {
            Self::Admission(cause) => (cause, Default::default()),
            Self::Preparation { cause, context } => (cause, context),
            other => return other,
        };
        update(&mut context);
        Self::Preparation { cause, context }
    }
}

crate::query_denial_report!(impl [Stop: std::error::Error + Send + Sync + 'static] WorthQueryCanonicalIdentityStop<Stop>, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Derivation(..) => description!(
            "query.admission.canonical_identity.derivation",
            InvalidInput,
            "Canonical identity: derivation.",
        ),
        Self::Construction(..) => description!(
            "query.admission.canonical_identity.construction",
            InvalidInput,
            "Canonical identity: construction.",
        ),
        Self::Admission(..) => description!(
            "query.admission.canonical_identity.admission",
            InvalidInput,
            "Canonical identity: admission.",
        ),
        Self::Preparation { .. } => description!(
            "query.admission.canonical_identity.preparation",
            InvalidInput,
            "Canonical identity: preparation.",
        ),
        Self::AccountingOverflow => description!(
            "query.admission.canonical_identity.accounting_overflow",
            Exhausted,
            "Canonical identity: accounting overflow.",
        ),
        Self::AllocationFailed(_) => description!(
            "query.admission.canonical_identity.allocation_failed",
            Exhausted,
            "Query could not allocate canonical preparation storage.",
        ),
        Self::AllocationUnavailable => description!(
            "query.admission.canonical_identity.allocation_unavailable",
            Exhausted,
            "Canonical identity: allocation unavailable.",
        ),
        Self::UnsupportedSortImplementation(..) => description!(
            "query.admission.canonical_identity.unsupported_sort_implementation",
            InvalidInput,
            "Canonical identity: unsupported sort implementation.",
        ),
    }
});

impl<Stop: std::error::Error + Send + Sync + 'static> std::error::Error
    for WorthQueryCanonicalIdentityStop<Stop>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Admission(cause) => Some(cause),
            Self::AllocationFailed(cause) => Some(cause),
            Self::Preparation { cause, .. } => Some(cause),
            Self::Derivation(..)
            | Self::Construction(..)
            | Self::AccountingOverflow
            | Self::AllocationUnavailable
            | Self::UnsupportedSortImplementation(..) => None,
        }
    }
}
