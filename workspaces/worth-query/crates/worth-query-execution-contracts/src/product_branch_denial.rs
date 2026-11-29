use worth_relational::facade::branch::RelationalBranchBasisDenial;

/// A selected-basis read either stopped its request or was refused before effect.
/// The refusal kind is available only by explicitly handling the request stop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryProductBranchAdmissionDenial {
    Stopped(
        Result<
            crate::provider_session_denial_kind::WorthQueryProviderSessionDenialKind,
            crate::provider_session_denial_kind::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    Refused(WorthQueryProductBranchAdmissionRefusalKind),
    BridgeBasis(WorthQueryBridgeBasisRefusal),
    Activation(crate::product_activation_denial::WorthQueryProductActivationDenial),
}

/// Why a selected product basis could not be admitted for a read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProductBranchAdmissionRefusalKind {
    ExpectedDescriptionVersionUnsupported {
        supported: u16,
        actual: u16,
    },
    ExpectedDescriptionNameInvalid,
    ForeignPhase,
    /// The runtime's branch-observation state is unusable after an internal failure.
    ObservationStatePoisoned,
    /// The owner of the product branch is not available right now.
    OwnerUnavailable,
    /// The branch token or observation belongs to a different runtime.
    ForeignOwner,
    StaleIncarnation,
    /// The product branch has been retired.
    RetiredBranch,
    /// The branch changed lifecycle incarnation between selection and admission.
    IncarnationChanged,
    /// The owner rejected the observation request itself.
    ObservationRejected,
    /// The branch's source head moved while it was being observed.
    ObservationStaleSourceHead,
    /// The owner has no capacity for another branch observation.
    ObservationCapacityExhausted,
    /// The owner has no capacity for another custody entry.
    CustodyCapacityExhausted,
    /// The owner ran out of observation identities.
    ObservationIdentityExhausted,
    /// The program activation for the branch could not be read.
    ProductActivationUnavailable,
    ProductActivationRefused(
        crate::product_activation_denial::WorthQueryProductActivationRefusalKind,
    ),
    /// The Relational basis for the branch could not be retained.
    RelationalBasisUnavailable,
    /// A Relational snapshot for the branch could not be admitted.
    RelationalSnapshotUnavailable,
    /// The installed limit on concurrently active snapshots was reached.
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    /// No capacity remains to retain another basis.
    RetentionCapacityExhausted,
    /// The runtime ran out of basis-retention identities.
    RetentionIdentityExhausted,
    /// The runtime ran out of snapshot identities.
    SnapshotIdentityExhausted,
    /// The branch basis could not be retained for the Runtime Bridge.
    BridgeSourceUnavailable,
}

impl WorthQueryProductBranchAdmissionDenial {
    /// Project the failure at a policy boundary that classifies product selection.
    pub fn into_refusal_kind(
        self,
    ) -> Result<
        WorthQueryProductBranchAdmissionRefusalKind,
        Result<
            crate::provider_session_denial_kind::WorthQueryProviderSessionDenialKind,
            crate::provider_session_denial_kind::WorthQueryProviderSessionControlStopKind,
        >,
    > {
        use WorthQueryProductBranchAdmissionRefusalKind as Refusal;
        match self {
            Self::Stopped(stop) => Err(stop),
            Self::Refused(refusal) => Ok(refusal),
            Self::BridgeBasis(_) => Ok(Refusal::BridgeSourceUnavailable),
            Self::Activation(crate::product_activation_denial::WorthQueryProductActivationDenial::PublicationInProgress) => {
                Ok(Refusal::ProductActivationUnavailable)
            }
            Self::Activation(cause) => Ok(Refusal::ProductActivationRefused(cause.kind())),
        }
    }

    pub const fn is_transient(&self) -> bool {
        match self {
            Self::Stopped(_) => false,
            Self::Refused(kind) => kind.is_transient(),
            Self::BridgeBasis(_) => true,
            Self::Activation(cause) => matches!(
                cause, crate::product_activation_denial::WorthQueryProductActivationDenial::PublicationInProgress
            ),
        }
    }
}
impl WorthQueryProductBranchAdmissionRefusalKind {
    pub const fn is_transient(self) -> bool {
        matches!(
            self,
            Self::OwnerUnavailable
                | Self::ObservationCapacityExhausted
                | Self::CustodyCapacityExhausted
                | Self::ObservationStaleSourceHead
                | Self::ProductActivationUnavailable
                | Self::RelationalBasisUnavailable
                | Self::RelationalSnapshotUnavailable
                | Self::ActiveSnapshotCapacityExhausted { .. }
                | Self::RetentionCapacityExhausted
                | Self::BridgeSourceUnavailable
        )
    }
}

impl From<crate::product_activation_denial::WorthQueryProductActivationDenial>
    for WorthQueryProductBranchAdmissionDenial
{
    fn from(denial: crate::product_activation_denial::WorthQueryProductActivationDenial) -> Self {
        Self::Activation(denial)
    }
}

#[cfg(test)]
mod tests {
    use super::WorthQueryProductBranchAdmissionDenial as Admission;
    use crate::product_activation_denial::WorthQueryProductActivationDenial as Activation;

    #[test]
    fn only_activation_publication_races_are_transient() {
        assert!(Admission::from(Activation::PublicationInProgress).is_transient());
        for denial in [
            Activation::CapacityExhausted,
            Activation::AllocationRejected(Vec::<u8>::new().try_reserve(usize::MAX).unwrap_err()),
            Activation::UnknownProductBranch,
            Activation::RegistryUnavailable,
            Activation::GateUnavailable,
            Activation::ProgramSupportUnavailable,
        ] {
            let kind = denial.kind();
            assert!(!Admission::from(denial).is_transient(), "{kind:?}");
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryProductBranchAdmissionDenial, denial => {
    match denial {
        Self::Stopped(Ok(cause)) => cause.report_description(),
        Self::Stopped(Err(cause)) => cause.report_description(),
        Self::Refused(cause) => cause.report_description(),
        Self::BridgeBasis(cause) => cause.report_description(),
        Self::Activation(cause) => cause.report_description(),
    }
});

impl std::error::Error for WorthQueryProductBranchAdmissionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stopped(Ok(cause)) => Some(cause),
            Self::Stopped(Err(cause)) => Some(cause),
            Self::Refused(cause) => Some(cause),
            Self::BridgeBasis(cause) => Some(cause),
            Self::Activation(cause) => Some(cause),
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryProductBranchAdmissionRefusalKind, denial => {
    use worth_execution::report::{Disposition::{Escalate, Retry}, RetryHint::{AfterBackoff, AfterBasisAdvance}};
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ExpectedDescriptionVersionUnsupported { .. } => description!(
            "query.contracts.product_branch_admission_refusal.expected_description_version_unsupported",
            InvalidInput,
            "Product branch admission refusal: expected description version unsupported.",
        ),
        Self::ExpectedDescriptionNameInvalid => description!(
            "query.contracts.product_branch_admission_refusal.expected_description_name_invalid",
            InvalidInput,
            "Product branch admission refusal: expected description name invalid.",
        ),
        Self::ForeignPhase => description!(
            "query.contracts.product_branch_admission_refusal.foreign_phase",
            Conflict,
            "Product branch admission refusal: foreign phase.",
        ),
        Self::ObservationStatePoisoned => description!(
            "query.contracts.product_branch_admission_refusal.observation_state_poisoned",
            Defect,
            "Product branch admission refusal: observation state poisoned.",
        ),
        Self::OwnerUnavailable => description!(
            "query.contracts.product_branch_admission_refusal.owner_unavailable",
            Unavailable,
            "The product branch owner is unavailable."
        ).with_disposition(worth_execution::report::Disposition::Retry(
            worth_execution::report::RetryHint::WithFreshAuthority,
        )),
        Self::ForeignOwner => description!(
            "query.contracts.product_branch_admission_refusal.foreign_owner",
            Conflict,
            "Product branch admission refusal: foreign owner.",
        ),
        Self::StaleIncarnation => description!(
            "query.contracts.product_branch_admission_refusal.stale_incarnation",
            Conflict,
            "Product branch admission refusal: stale incarnation.",
        ).with_disposition(Retry(AfterBasisAdvance)),
        Self::RetiredBranch => description!(
            "query.contracts.product_branch_admission_refusal.retired_branch",
            Conflict,
            "Product branch admission refusal: retired branch.",
        ).with_disposition(Retry(AfterBasisAdvance)),
        Self::IncarnationChanged => description!(
            "query.contracts.product_branch_admission_refusal.incarnation_changed",
            Conflict,
            "Product branch admission refusal: incarnation changed.",
        ).with_disposition(Retry(AfterBasisAdvance)),
        Self::ObservationRejected => description!(
            "query.contracts.product_branch_admission_refusal.observation_rejected",
            InvalidInput,
            "Product branch admission refusal: observation rejected.",
        ),
        Self::ObservationStaleSourceHead => description!(
            "query.contracts.product_branch_admission_refusal.observation_stale_source_head",
            Conflict,
            "Product branch admission refusal: observation stale source head.",
        ).with_disposition(Retry(AfterBasisAdvance)),
        Self::ObservationCapacityExhausted => description!(
            "query.contracts.product_branch_admission_refusal.observation_capacity_exhausted",
            Exhausted,
            "Product branch admission refusal: observation capacity exhausted.",
        ).with_disposition(Retry(AfterBackoff)),
        Self::CustodyCapacityExhausted => description!(
            "query.contracts.product_branch_admission_refusal.custody_capacity_exhausted",
            Exhausted,
            "Product branch admission refusal: custody capacity exhausted.",
        ).with_disposition(Retry(AfterBackoff)),
        Self::ObservationIdentityExhausted => description!(
            "query.contracts.product_branch_admission_refusal.observation_identity_exhausted",
            Exhausted,
            "Product branch admission refusal: observation identity exhausted.",
        ).with_disposition(Escalate),
        Self::ProductActivationUnavailable => description!(
            "query.contracts.product_branch_admission_refusal.product_activation_unavailable",
            Unavailable,
            "Product branch admission refusal: product activation unavailable.",
        ).with_disposition(Retry(AfterBackoff)),
        Self::ProductActivationRefused(cause) => description!(
            "query.contracts.product_branch_admission_refusal.product_activation_refused",
            from cause,
            "Product branch admission refusal: product activation refused.",
        ),
        Self::RelationalBasisUnavailable => description!(
            "query.contracts.product_branch_admission_refusal.relational_basis_unavailable",
            Unavailable,
            "Product branch admission refusal: relational basis unavailable.",
        ).with_disposition(Retry(AfterBackoff)),
        Self::RelationalSnapshotUnavailable => description!(
            "query.contracts.product_branch_admission_refusal.relational_snapshot_unavailable",
            Unavailable,
            "Product branch admission refusal: relational snapshot unavailable.",
        ).with_disposition(Retry(AfterBackoff)),
        Self::ActiveSnapshotCapacityExhausted { .. } => description!(
            "query.contracts.product_branch_admission_refusal.active_snapshot_capacity_exhausted",
            Exhausted,
            "Product branch admission refusal: active snapshot capacity exhausted.",
        ).with_disposition(Retry(AfterBackoff)),
        Self::RetentionCapacityExhausted => description!(
            "query.contracts.product_branch_admission_refusal.retention_capacity_exhausted",
            Exhausted,
            "Product branch admission refusal: retention capacity exhausted.",
        ).with_disposition(Retry(AfterBackoff)),
        Self::RetentionIdentityExhausted => description!(
            "query.contracts.product_branch_admission_refusal.retention_identity_exhausted",
            Exhausted,
            "Product branch admission refusal: retention identity exhausted.",
        ).with_disposition(Escalate),
        Self::SnapshotIdentityExhausted => description!(
            "query.contracts.product_branch_admission_refusal.snapshot_identity_exhausted",
            Exhausted,
            "Product branch admission refusal: snapshot identity exhausted.",
        ).with_disposition(Escalate),
        Self::BridgeSourceUnavailable => description!(
            "query.contracts.product_branch_admission_refusal.bridge_source_unavailable",
            Unavailable,
            "Product branch admission refusal: bridge source unavailable.",
        ).with_disposition(Retry(AfterBackoff)),
    }
});

impl std::error::Error for WorthQueryProductBranchAdmissionRefusalKind {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::ProductActivationRefused(cause) = self {
            Some(cause)
        } else {
            None
        }
    }
}

/// The original Relational refusal when retaining a product basis for Bridge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryBridgeBasisRefusal(RelationalBranchBasisDenial);

impl WorthQueryBridgeBasisRefusal {
    pub const fn relational_denial(&self) -> &RelationalBranchBasisDenial {
        &self.0
    }
}

impl WorthQueryProductBranchAdmissionDenial {
    pub fn bridge_basis_refused(cause: RelationalBranchBasisDenial) -> Self {
        Self::BridgeBasis(WorthQueryBridgeBasisRefusal(cause))
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryBridgeBasisRefusal,
    denial => crate::relational_commit_denial::relational_branch_basis_kind(denial.relational_denial())
        .report_description()
);

impl std::error::Error for WorthQueryBridgeBasisRefusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}
