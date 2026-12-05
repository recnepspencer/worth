use super::{
    InstallationDenialCause as Cause, WorthQueryPrimaryGraphInstallationDenial as Denial,
    WorthQueryPrimaryGraphInstallationDenialKind as Kind,
};
use worth_execution::report::{Disposition::Retry, RetryHint};

worth_query_admission::query_denial_report!(Denial, denial => {
    if let Some(cause) = &denial.cause {
        return worth_query_admission::query_denial_description!(
            "query.graph.installation", from &**cause, "The primary graph could not be installed."
        );
    }
    if denial.kind == Kind::ReadingMemoUndisclosed {
        return worth_query_admission::integration::denial_report::DenialDescription::new(
            worth_query_admission::query_denial_description!(@code "query.graph.installation"),
            worth_execution::report::DenialClass::InvalidInput,
            super::super::ordinary_read::reading_table::GOVERNED_MEMO_HINT,
        );
    }
    denial.kind.report_description()
}; denial => match &denial.cause {
    Some(cause) => Some(&**cause),
    None => Some(&denial.kind),
});

worth_query_admission::query_denial_report!(
    Kind, "query.graph.installation", "The primary graph could not be installed.",
    match {
        Self::ExecutionDenied { kind } => (from kind),
        Self::ExecutionControlStopped { kind } => (from kind),
        Self::NativeAllocation { kind: worth_execution::ExecutionAllocationDenialClass::Request(cause), .. } => (from cause),
        Self::NativeAllocation { kind: worth_execution::ExecutionAllocationDenialClass::Physical(cause), .. } => (from cause),
        Self::NativeInitialPublicationUnresolved | Self::RelationalDurabilityUnresolved => (Indeterminate),
        Self::RelationalDeferred(cause) => (from cause),
        Self::NativeInitialPublicationBusy | Self::RetentionOwnerUnavailable |
        Self::PatchPositionReservationContended =>
            (Conflict, Retry(RetryHint::AfterBackoff)),
        Self::ForeignRuntime | Self::AuthorizationPolicyRejected => (Authorization),
        Self::StaleInstalledSchema => (Conflict, Retry(RetryHint::WithFreshAuthority)),
        Self::BindingNotInstalled => (NotFound),
        Self::RetentionCapacityExhausted | Self::RetentionIdentityExhausted |
        Self::RetentionRootSetTooLarge | Self::SnapshotIdentityExhausted |
        Self::SavepointCapacityExhausted { .. } | Self::SavepointIdentityExhausted |
        Self::CandidateCapacityExhausted { .. } | Self::CandidateIdentityExhausted |
        Self::PublishedSnapshotCapacityExhausted { .. } | Self::ProposalIdentityExhausted |
        Self::SourceProgramIdentityExhausted | Self::TransitionEntityScanBoundExceeded { .. } =>
            (Exhausted),
        _ => (InvalidInput),
    }
);

worth_query_admission::query_denial_report!(
    Cause, "query.graph.installation_cause", "An owner refused primary graph installation.",
    match {
        Self::Authorization(cause) => (from cause),
        Self::BridgeConditional(_) => (InvalidInput),
        Self::BridgeBuild(cause) => (from cause),
        Self::Content(cause) => (from cause),
        Self::Readiness(cause) => (from cause),
        Self::NativeCommit { execution } => (from execution),
        Self::BranchBasis(cause) => (from cause),
        Self::NativeRecovery(worth_relational::facade::durability::RelationalRecoveryStop::Content(cause)) =>
            (from cause),
        Self::Schema(cause) => (InvalidInput; cause),
        Self::OperationInstallation(cause) if operation_not_installed(cause.kind()) =>
            (NotFound; cause),
        Self::OperationInstallation(cause) => (InvalidInput; cause),
        Self::InitialSchema(_) | Self::ValueEncoding(_) | Self::FieldEncoding { .. } |
        Self::Staging(_) => (InvalidInput),
        Self::IndexExecution(_) | Self::ManagedSource(_) | Self::NativeRecovery(_) |
        Self::RuntimeConstruction(_) | Self::TransactionAdmission(_) => (Unavailable),
    }
);

/// A binding or operation absent from the installed schema stays `NotFound`;
/// every other operation refusal is a program defect.
fn operation_not_installed(
    kind: worth_query_installation::facade::WorthQueryApplicationOperationInstallationDenialKind,
) -> bool {
    use worth_query_installation::facade::WorthQueryApplicationOperationInstallationDenialKind as Kind;
    matches!(
        kind,
        Kind::MutationBindingNotInstalled
            | Kind::MutationBindingOperationNotInstalled
            | Kind::OperationNotInstalled
            | Kind::MutationSourceQueryNotInstalled
            | Kind::SourceDisclosureQueryNotInstalled
            | Kind::MutationOutputEntityNotInstalled
    )
}
