/// Why installing, reinstalling, or admitting a conditional runtime was
/// refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryConditionalRuntimeInstallationDenialKind {
    /// Native refused retained content before a reconstruction result existed.
    Content(worth_relational::facade::content::RelationalContentDenial),
    /// Boxed: every other kind would otherwise reserve its bytes inline.
    Readiness(
        Box<super::super::super::application_contribution::WorthQueryOutputReadinessContractDenial>,
    ),
    ReadExecution(
        Result<
            crate::domain_computation::WorthQueryProviderSessionDenialKind,
            crate::domain_computation::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    /// Bridge retained the native conditional or Signal refusal, boxed as in
    /// the output-demand kind: every other kind would reserve its bytes inline.
    BridgeConditional(Box<worth_runtime_bridge::facade::BridgeConditionalDenialKind>),
    ManagedTemporal(worth_runtime_bridge::facade::BridgeManagedTemporalDenialKind),
    /// The application schema or runtime publication was rejected.
    PrimaryGraphPublication(Box<super::super::super::WorthQueryPrimaryGraphInstallationDenial>),
    /// A binding does not belong to this installation.
    ForeignBinding,
    AuthoredProviderSourceRequired,
    /// A failed native terminal must be released through fresh progression before reconstitution.
    ManagedCleanupRetained(crate::domain_computation::WorthQueryMutationCleanupFailureKind),
    /// An allocated application resource still owns Native/provider/recovery custody.
    ResourceCleanupRetained,
    /// Another owning handle still retains the exact installed runtime.
    RuntimeKeepaliveRetained,
    /// The adopting Query runtime does not own its application's lifecycle.
    ApplicationHomeOwnsLifecycle,
    /// The same binding was installed twice.
    DuplicateBinding,
    /// Not every expected conditional binding was installed.
    IncompleteBindingInventory,
    /// The Runtime Bridge rejected the conditional runtime.
    BridgeRejected,
    /// The principal for reconstruction could not be resolved.
    ReconstructionPrincipal,
    /// The scope for reconstruction could not be resolved.
    ReconstructionScope,
    /// The reconstruction query was refused.
    ReconstructionQuery,
    /// The installed limit on concurrently active snapshots was reached.
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    /// No capacity remains to retain a basis.
    RetentionCapacityExhausted,
    /// Original request or physical backing refusal before retaining conditional watches.
    RetentionAllocation(worth_execution::ExecutionAllocationDenial),
    /// The runtime ran out of basis-retention identities.
    RetentionIdentityExhausted,
    /// The runtime ran out of snapshot identities.
    SnapshotIdentityExhausted,
    /// Projecting a reconstruction row into a temporal intent failed.
    ReconstructionProjection,
    /// A reconstructed temporal intent was rejected.
    ReconstructionIntent,
    /// The installation changed; build a new runtime with fresh bindings instead
    /// of reinstalling.
    RebindRequired,
}

impl From<super::super::super::application_contribution::WorthQueryOutputReadinessContractDenial>
    for WorthQueryConditionalRuntimeInstallationDenial
{
    fn from(
        cause: super::super::super::application_contribution::WorthQueryOutputReadinessContractDenial,
    ) -> Self {
        let subject = cause.to_string();
        Self::new(
            WorthQueryConditionalRuntimeInstallationDenialKind::Readiness(Box::new(cause)),
            subject,
        )
    }
}

/// Refusal to install, reinstall, or admit a conditional runtime.
///
/// [`Self::kind`] says why and [`Self::subject`] names what was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryConditionalRuntimeInstallationDenial {
    kind: WorthQueryConditionalRuntimeInstallationDenialKind,
    subject: String,
}

impl WorthQueryConditionalRuntimeInstallationDenial {
    pub(crate) fn new(
        kind: WorthQueryConditionalRuntimeInstallationDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            subject: subject.into(),
        }
    }

    pub fn kind(&self) -> WorthQueryConditionalRuntimeInstallationDenialKind {
        self.kind.clone()
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

/// Crate-boundary internal port for `WorthQueryConditionalRuntimeInstallationDenial`.
/// Never exported on `worth-query-execution::facade` or Host.
pub trait ConditionalRuntimeInstallationDenialInternalPort: Sized {
    fn from_kind_and_subject(
        kind: WorthQueryConditionalRuntimeInstallationDenialKind,
        subject: impl Into<String>,
    ) -> Self;
}

impl ConditionalRuntimeInstallationDenialInternalPort
    for WorthQueryConditionalRuntimeInstallationDenial
{
    fn from_kind_and_subject(
        kind: WorthQueryConditionalRuntimeInstallationDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self::new(kind, subject)
    }
}

pub fn foreign_binding_denial(
    subject: impl Into<String>,
) -> WorthQueryConditionalRuntimeInstallationDenial {
    WorthQueryConditionalRuntimeInstallationDenial::new(
        WorthQueryConditionalRuntimeInstallationDenialKind::ForeignBinding,
        subject,
    )
}

use worth_execution::report::{Disposition::Retry, RetryHint};

worth_query_admission::query_denial_report!(
    WorthQueryConditionalRuntimeInstallationDenial, forwarding kind
);
worth_query_admission::query_denial_report!(
    WorthQueryConditionalRuntimeInstallationDenialKind,
    "query.conditional.installation",
    "The conditional runtime could not be installed.",
    match {
        Self::Content(cause) => (from cause),
        Self::Readiness(cause) => (from &**cause),
        Self::ReadExecution(Ok(cause)) => (from cause),
        Self::ReadExecution(Err(cause)) => (from cause),
        Self::PrimaryGraphPublication(cause) => (from &**cause),
        Self::BridgeConditional(cause) if matches!(**cause,
            worth_runtime_bridge::facade::BridgeConditionalDenialKind::ConditionalRetentionCapacity |
            worth_runtime_bridge::facade::BridgeConditionalDenialKind::ConditionalTargetReferenceExhausted) =>
            (Exhausted),
        Self::BridgeConditional(_) => (InvalidInput),
        Self::ManagedTemporal(
            worth_runtime_bridge::facade::BridgeManagedTemporalDenialKind::IntentCapacityExhausted |
            worth_runtime_bridge::facade::BridgeManagedTemporalDenialKind::RetentionCapacityExhausted
        ) => (Exhausted),
        Self::ManagedTemporal(worth_runtime_bridge::facade::BridgeManagedTemporalDenialKind::IntentRevisionConflict) =>
            (Conflict, Retry(RetryHint::AfterBasisAdvance)),
        Self::ManagedTemporal(_) => (InvalidInput),
        Self::ManagedCleanupRetained(cause) => (from cause),
        Self::RetentionAllocation(cause) => (from cause),
        Self::ForeignBinding => (Authorization),
        Self::ActiveSnapshotCapacityExhausted { .. } | Self::RetentionCapacityExhausted |
        Self::RetentionIdentityExhausted | Self::SnapshotIdentityExhausted => (Exhausted),
        Self::RuntimeKeepaliveRetained | Self::ResourceCleanupRetained =>
            (Conflict, Retry(RetryHint::AfterBackoff)),
        Self::RebindRequired => (Conflict, Retry(RetryHint::WithFreshAuthority)),
        Self::ReconstructionPrincipal | Self::ReconstructionScope | Self::ReconstructionQuery |
        Self::ReconstructionProjection | Self::ReconstructionIntent => (Unavailable),
        Self::AuthoredProviderSourceRequired | Self::ApplicationHomeOwnsLifecycle |
        Self::DuplicateBinding | Self::IncompleteBindingInventory => (InvalidInput),
        Self::BridgeRejected => (Defect),
    }
);
