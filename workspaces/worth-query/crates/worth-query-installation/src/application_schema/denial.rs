use crate::application_operation::{
    WorthQueryApplicationOperationInstallationDenial,
    WorthQueryApplicationOperationInstallationDenialKind as OperationDenialKind,
};
use crate::application_query::{
    WorthQueryApplicationQueryInstallationDenial,
    WorthQueryApplicationQueryInstallationDenialKind as QueryDenialKind,
};
use WorthQueryInstalledApplicationSchemaDenialKind as SchemaDenialKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInstalledApplicationSchemaDenialKind {
    DomainNotInstalled,
    SchemaNotInstalled,
    SchemaMeaningChanged,
    ForeignRuntime,
    StaleGeneration,
    PackageIdentityChanged,
    AdmissionIdentityChanged,
    AuthorityMismatch,
    CapabilityInstallationDenied,
    QueryInstallationDenied,
    InvalidInspectionDefinition,
    InspectionBindingMeaningChanged,
    InspectionUnavailable,
    InvalidManagedIndexDefinition,
    ManagedIndexBindingMeaningChanged,
    ManagedIndexSourceUnsupported,
    ManagedIndexParentUnsupported,
    ManagedIndexUnavailable,
    ResourceInstallationDenied,

    OperationInstallationDenied,
    PreImageDemandNotCoveredByAuthoredAnchors,
    DerivedSourceUnavailable,
    /// An operation deletes an owner without declaring its whole cascade.
    CascadeAuthorityMissing,
    ContentBindingMissing,
    ContentFormatDuplicate,
    ContentFormatMismatch,
    FieldBindingMissing,
    FieldBindingUnexpected,
    FieldBindingContractMismatch,
    FieldBindingNativeContractMissing,
    CanonicalEntryBudgetExceeded,
    CanonicalEncodedByteBudgetExceeded,
    CanonicalDigestSlotRejected,
    NamingSchemeCyclicRoleOrder,
    NamingSchemeMissingSplitDiscriminator,
    NamingSchemeDuplicate,
    NamingSchemeInvalid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryInstalledApplicationSchemaDenial {
    kind: WorthQueryInstalledApplicationSchemaDenialKind,
    subject: SchemaDenialSubject,
    canonical_denial: Option<worth_foundational::facade::CanonicalDigestDerivationDenial>,
    cascade_authority: Option<super::compilation::cascade_authority::WorthQueryCascadeAuthorityGap>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum SchemaDenialSubject {
    Direct(String),
    Query(Box<WorthQueryApplicationQueryInstallationDenial>),
    Operation(Box<WorthQueryApplicationOperationInstallationDenial>),
}

impl WorthQueryInstalledApplicationSchemaDenial {
    pub(crate) fn new(
        kind: WorthQueryInstalledApplicationSchemaDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            subject: SchemaDenialSubject::Direct(subject.into()),
            canonical_denial: None,
            cascade_authority: None,
        }
    }

    pub const fn kind(&self) -> WorthQueryInstalledApplicationSchemaDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        match &self.subject {
            SchemaDenialSubject::Direct(subject) => subject,
            SchemaDenialSubject::Query(denial) => denial.subject(),
            SchemaDenialSubject::Operation(denial) => denial.operation(),
        }
    }

    pub const fn canonical_denial(
        &self,
    ) -> Option<&worth_foundational::facade::CanonicalDigestDerivationDenial> {
        self.canonical_denial.as_ref()
    }

    /// The undeclared cascade effect of a `CascadeAuthorityMissing` denial.
    pub const fn cascade_authority(
        &self,
    ) -> Option<&super::compilation::cascade_authority::WorthQueryCascadeAuthorityGap> {
        self.cascade_authority.as_ref()
    }

    pub(crate) fn missing_cascade_authority(
        gap: super::compilation::cascade_authority::WorthQueryCascadeAuthorityGap,
    ) -> Self {
        let mut denial = Self::new(
            WorthQueryInstalledApplicationSchemaDenialKind::CascadeAuthorityMissing,
            gap.operation.clone(),
        );
        denial.cascade_authority = Some(gap);
        denial
    }

    /// The query installation refusal that stopped schema compilation.
    pub fn query_denial(&self) -> Option<&WorthQueryApplicationQueryInstallationDenial> {
        match &self.subject {
            SchemaDenialSubject::Query(denial) => Some(denial),
            SchemaDenialSubject::Direct(_) | SchemaDenialSubject::Operation(_) => None,
        }
    }

    /// The operation installation refusal that stopped schema compilation.
    pub fn operation_denial(&self) -> Option<&WorthQueryApplicationOperationInstallationDenial> {
        match &self.subject {
            SchemaDenialSubject::Operation(denial) => Some(denial),
            SchemaDenialSubject::Direct(_) | SchemaDenialSubject::Query(_) => None,
        }
    }

    pub(crate) fn from_query_denial(cause: WorthQueryApplicationQueryInstallationDenial) -> Self {
        Self {
            kind: query_schema_kind(cause.kind()),
            canonical_denial: cause.canonical_denial().copied(),
            subject: SchemaDenialSubject::Query(Box::new(cause)),
            cascade_authority: None,
        }
    }

    pub(crate) fn from_operation_denial(
        cause: WorthQueryApplicationOperationInstallationDenial,
    ) -> Self {
        let kind = if cause.kind() == OperationDenialKind::PreImageDemandNotCoveredByAuthoredAnchors
        {
            SchemaDenialKind::PreImageDemandNotCoveredByAuthoredAnchors
        } else {
            SchemaDenialKind::OperationInstallationDenied
        };
        Self {
            kind,
            canonical_denial: cause.canonical_denial().copied(),
            subject: SchemaDenialSubject::Operation(Box::new(cause)),
            cascade_authority: None,
        }
    }

    pub(crate) fn with_canonical_denial(
        mut self,
        cause: worth_foundational::facade::CanonicalDigestDerivationDenial,
    ) -> Self {
        self.canonical_denial = Some(cause);
        self
    }
}

fn query_schema_kind(kind: QueryDenialKind) -> SchemaDenialKind {
    match kind {
        QueryDenialKind::InvalidInspectionDefinition => {
            SchemaDenialKind::InvalidInspectionDefinition
        }
        QueryDenialKind::InspectionBindingMeaningChanged => {
            SchemaDenialKind::InspectionBindingMeaningChanged
        }
        QueryDenialKind::InspectionUnavailable => SchemaDenialKind::InspectionUnavailable,
        QueryDenialKind::InvalidManagedIndexDefinition => {
            SchemaDenialKind::InvalidManagedIndexDefinition
        }
        QueryDenialKind::ManagedIndexBindingMeaningChanged => {
            SchemaDenialKind::ManagedIndexBindingMeaningChanged
        }
        QueryDenialKind::ManagedIndexSourceUnsupported => {
            SchemaDenialKind::ManagedIndexSourceUnsupported
        }
        QueryDenialKind::ManagedIndexParentUnsupported => {
            SchemaDenialKind::ManagedIndexParentUnsupported
        }
        QueryDenialKind::ManagedIndexUnavailable => SchemaDenialKind::ManagedIndexUnavailable,
        QueryDenialKind::CanonicalEntryBudgetExceeded => {
            SchemaDenialKind::CanonicalEntryBudgetExceeded
        }
        QueryDenialKind::CanonicalEncodedByteBudgetExceeded => {
            SchemaDenialKind::CanonicalEncodedByteBudgetExceeded
        }
        QueryDenialKind::CanonicalDigestSlotRejected => {
            SchemaDenialKind::CanonicalDigestSlotRejected
        }
        QueryDenialKind::BindingIdentityCollision
        | QueryDenialKind::BindingMeaningChanged
        | QueryDenialKind::BindingPrincipalMeaningChanged
        | QueryDenialKind::BindingQueryMeaningChanged
        | QueryDenialKind::BindingQueryNotInstalled
        | QueryDenialKind::BindingResultLimitIsZero
        | QueryDenialKind::BindingScopeMeaningChanged
        | QueryDenialKind::InvalidBindingIdentity
        | QueryDenialKind::QueryNotInstalled
        | QueryDenialKind::QueryMeaningChanged
        | QueryDenialKind::AuthorizationNotInstalled
        | QueryDenialKind::LiveEffectNotInstalled
        | QueryDenialKind::LiveScopeIdentityNotInstalled
        | QueryDenialKind::LiveTargetIdentityNotInstalled
        | QueryDenialKind::RelationNotInstalled
        | QueryDenialKind::ForeignRuntime
        | QueryDenialKind::StaleGeneration
        | QueryDenialKind::SchemaMeaningChanged
        | QueryDenialKind::PackageIdentityChanged
        | QueryDenialKind::AuthorityMismatch
        | QueryDenialKind::InvalidGraphObligationContract => {
            SchemaDenialKind::QueryInstallationDenied
        }
    }
}

impl std::fmt::Display for WorthQueryInstalledApplicationSchemaDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "installed application schema denied: {:?} ({})",
            self.kind,
            self.subject()
        )
    }
}

impl std::error::Error for WorthQueryInstalledApplicationSchemaDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.subject {
            SchemaDenialSubject::Direct(_) => self.canonical_denial().map(|cause| cause as _),
            SchemaDenialSubject::Query(cause) => Some(cause.as_ref()),
            SchemaDenialSubject::Operation(cause) => Some(cause.as_ref()),
        }
    }
}
