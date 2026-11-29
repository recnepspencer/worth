//! Home retirement owner classification and head-cell registration stop.

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum WorthQueryHomeRetirementOwner {
    ProgramRuntime,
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
        Self::LookupChanged => description!(
            "query.contracts.head_cell_registration.lookup_changed",
            Conflict,
            "Head cell registration: lookup changed.",
        ),
    }
});

impl std::error::Error for HeadCellRegistrationStop {}
