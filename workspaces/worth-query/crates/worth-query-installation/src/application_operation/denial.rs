use crate::application_aftermath::WorthQueryAftermathInstallationDenial;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationOperationInstallationDenialKind {
    PreImageDemandNotCoveredByAuthoredAnchors,
    MutationBindingIdentityCollision,
    MutationBindingNotInstalled,
    MutationBindingMeaningChanged,
    MutationBindingOperationNotInstalled,
    MutationBindingOperationMeaningChanged,
    MutationBindingPrincipalMeaningChanged,
    MutationBindingResultMeaningChanged,
    MutationBindingScopeMeaningChanged,
    MutationBindingHandlerMeaningChanged,
    MutationBindingIdempotencyMeaningChanged,
    MutationBindingOutputMeaningChanged,
    MutationSourceQueryNotInstalled,
    InvalidSourceDisclosureBinding,
    SourceDisclosureQueryNotInstalled,
    SourceDisclosureMeaningChanged,
    InvalidMutationBindingIdentity,
    InvalidMutationHandlerIdentity,
    InvalidMutationIdempotencyIdentity,
    InvalidMutationOutputRole,
    MutationOutputEntityNotInstalled,
    OperationNotInstalled,
    OperationMeaningChanged,
    MissingAbilityPolicy,
    MissingAuthorizationContract,
    MissingProgram,
    ConflictingAuthorizationContract,
    InvalidMutationPreconditionContract,
    CanonicalEntryBudgetExceeded,
    CanonicalEncodedByteBudgetExceeded,
    CanonicalDigestSlotRejected,
    InvalidGraphObligationContract,
    AftermathInstallationDenied,
    AmbiguousExternalEffectContract,
    AmbiguousAftermathContract,
    ForeignRuntime,
    StaleGeneration,
    SchemaMeaningChanged,
    PackageIdentityChanged,
    AuthorityMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationOperationInstallationDenial {
    kind: WorthQueryApplicationOperationInstallationDenialKind,
    operation: String,
    canonical_denial: Option<worth_foundational::facade::CanonicalDigestDerivationDenial>,
    aftermath_denial: Option<Box<WorthQueryAftermathInstallationDenial>>,
}

impl WorthQueryApplicationOperationInstallationDenial {
    pub(crate) fn new(
        kind: WorthQueryApplicationOperationInstallationDenialKind,
        operation: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            operation: operation.into(),
            canonical_denial: None,
            aftermath_denial: None,
        }
    }

    pub const fn kind(&self) -> WorthQueryApplicationOperationInstallationDenialKind {
        self.kind
    }

    pub fn operation(&self) -> &str {
        &self.operation
    }

    /// Exact canonical refusal, including requested and maximum entry/byte counts.
    /// The cause type is available through `worth_query_host::facade::domain`.
    pub const fn canonical_denial(
        &self,
    ) -> Option<&worth_foundational::facade::CanonicalDigestDerivationDenial> {
        self.canonical_denial.as_ref()
    }

    /// The exact aftermath refusal, including the subject selected by its validator.
    pub fn aftermath_denial(&self) -> Option<&WorthQueryAftermathInstallationDenial> {
        self.aftermath_denial.as_deref()
    }

    pub(crate) fn from_aftermath_denial(
        kind: WorthQueryApplicationOperationInstallationDenialKind,
        operation: impl Into<String>,
        cause: WorthQueryAftermathInstallationDenial,
    ) -> Self {
        let mut denial = Self::new(kind, operation);
        denial.aftermath_denial = Some(Box::new(cause));
        denial
    }

    pub(super) fn with_canonical_denial(
        mut self,
        denial: worth_foundational::facade::CanonicalDigestDerivationDenial,
    ) -> Self {
        self.canonical_denial = Some(denial);
        self
    }
}

impl std::fmt::Display for WorthQueryApplicationOperationInstallationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "installed application operation denied: {:?} ({})",
            self.kind, self.operation
        )?;
        if let Some(denial) = self.canonical_denial {
            write!(formatter, ": {denial:?}")?;
        }
        Ok(())
    }
}

impl std::error::Error for WorthQueryApplicationOperationInstallationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self.aftermath_denial() {
            Some(cause) => Some(cause),
            None => self.canonical_denial().map(|cause| cause as _),
        }
    }
}
