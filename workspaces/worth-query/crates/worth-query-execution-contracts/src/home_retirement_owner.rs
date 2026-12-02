//! Home retirement owner classification and head-cell registration stop.

use worth_relational::facade::branch::RelationalBranchIdentityDenial;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum WorthQueryHomeRetirementOwner {
    ProgramRuntime,
    EnvironmentFork,
    ConditionalRuntime,
    InstalledResources,
    InstalledProducers,
    InstalledConditionals,
    InboundVerifiers,
    SigningOwners,
    RelationalSource,
    GraphProvider,
    ReceiptBases,
    PublicationReceipts,
    HomeMaintenance,
}

#[derive(Debug)]
pub enum HeadCellRegistrationStop {
    Admission(worth_relational::facade::mvcc::CompanionPreflightStop),
    Native(worth_relational::facade::mvcc::PublicationCompanionRegistrationStop),
    BranchIdentity(WorthQueryHeadCellBranchIdentityRefusal),
    LookupChanged,
}

impl From<worth_relational::facade::mvcc::CompanionPreflightStop> for HeadCellRegistrationStop {
    fn from(stop: worth_relational::facade::mvcc::CompanionPreflightStop) -> Self {
        Self::Admission(stop)
    }
}

worth_query_admission::query_denial_report!(HeadCellRegistrationStop, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Admission(..) => description!(
            "query.contracts.head_cell_registration.admission",
            InvalidInput,
            "Head cell registration: admission.",
        ),
        Self::Native(..) => description!(
            "query.contracts.head_cell_registration.native",
            InvalidInput,
            "Head cell registration: native.",
        ),
        Self::BranchIdentity(cause) => cause.report_description(),
        Self::LookupChanged => description!(
            "query.contracts.head_cell_registration.lookup_changed",
            Conflict,
            "Head cell registration: lookup changed.",
        ),
    }
});

impl std::error::Error for HeadCellRegistrationStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::BranchIdentity(cause) => Some(cause),
            Self::Admission(worth_relational::facade::mvcc::CompanionPreflightStop::Execution(
                cause,
            )) => Some(cause),
            Self::Admission(_) | Self::Native(_) | Self::LookupChanged => None,
        }
    }
}

impl HeadCellRegistrationStop {
    pub fn branch_identity_refused(cause: RelationalBranchIdentityDenial) -> Self {
        Self::BranchIdentity(WorthQueryHeadCellBranchIdentityRefusal(cause))
    }
}

/// Original branch identity lookup refusal before head-cell registration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryHeadCellBranchIdentityRefusal(RelationalBranchIdentityDenial);

impl WorthQueryHeadCellBranchIdentityRefusal {
    pub const fn relational_denial(&self) -> &RelationalBranchIdentityDenial {
        &self.0
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryHeadCellBranchIdentityRefusal, denial => {
        use worth_query_admission::query_denial_description as describe;
        match denial.relational_denial() {
            RelationalBranchIdentityDenial::ForeignRuntime { .. } => describe!(
                "query.contracts.head_cell_registration.foreign_runtime", Authorization,
                "Relational refused to resolve the branch in this runtime."
            ),
            RelationalBranchIdentityDenial::UnknownBranch(_) => describe!(
                "query.contracts.head_cell_registration.unknown_branch", NotFound,
                "Relational could not find the branch for head-cell registration."
            ),
            RelationalBranchIdentityDenial::IdentityMismatch => describe!(
                "query.contracts.head_cell_registration.identity_mismatch", Conflict,
                "The Relational branch identity did not match."
            ),
        }
    }
);

impl std::error::Error for WorthQueryHeadCellBranchIdentityRefusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}
