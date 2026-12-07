//! Why an undo or redo did not move, and how an end user is told.
use worth_query_execution::facade::application_home_integration::WorthQueryWorkspaceStepDenial as StepDenial;
use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial as MergeDenial;
use worth_runtime_world::facade::ProductBranchNavigationDenial as NavigationDenial;

use super::UndoHeadToken;
use crate::application_home::branch_catalog::BranchDenial;
use crate::application_home::branch_catalog::BranchName;
use crate::application_home::environment_fork::ForkDenial;
use crate::session::workspace::SessionWorkspaceDenial;

/// What an undo would have to pass and must not.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UndoRewindBarrier {
    /// The branch is protected or shared: reverse a change with a revert commit.
    SharedOrProtectedBranch,
    /// A commit in the step sent something outside the app.
    ExternalEffectCommitted,
    /// Outbound or inbound aftermath of a commit in the step is unsettled, or
    /// was committed.
    AftermathUnsettled,
    /// A Query obligation on the branch is still open.
    ObligationUnsettled,
    /// A modal group (workspace gesture) on the branch is still open.
    ActiveGroupInFlight,
}

/// Why an undo, redo or cursor read refused. Its end-user sentence is
/// [`WorthQueryUserFacingRefusal`](crate::refusal_summary::WorthQueryUserFacingRefusal).
///
/// Every refusal leaves the branch
/// as it was, except `RecoveryRequired` whose outcome is resolved on reopen.
#[derive(Debug)]
pub enum UndoDenial {
    HomeClosed,
    AuthenticationExpired,
    /// The principal may not move this branch. The same refusal whatever the
    /// branch holds.
    Unauthorized,
    /// A sandbox copy's own session cannot step its parent.
    ActiveBranchRequired,
    /// Protected or shared: use `session.branches().revert_commit`, or fork a
    /// personal branch.
    SharedBranchRequiresRevert {
        branch: Option<BranchName>,
    },
    /// Another editor committed or stepped since `expected` was read.
    HeadMoved {
        expected: UndoHeadToken,
        actual: UndoHeadToken,
    },
    /// Nothing earlier to return to.
    AtRoot,
    /// Nothing undone to redo.
    AtTip,
    RewindBlocked(UndoRewindBarrier),
    /// A step label must be 1..=256 bytes of text without control characters.
    InvalidLabel,
    /// The step may be durable. Reopen the Home to resolve its outcome.
    RecoveryRequired,
    /// An installed cross-branch invariant refused the head the step selects;
    /// `code` is the invariant's refusal code.
    CrossBranchRefused {
        code: String,
    },
    /// Storage, World or execution stopped the step; the code says which.
    Unavailable(String),
}

worth_query_admission::query_denial_report!(
    UndoDenial, "query.host.undo", "The undo or redo did not return a settled move.",
    match {
        Self::HomeClosed => (NotFound),
        Self::AuthenticationExpired | Self::Unauthorized => (Authorization),
        Self::ActiveBranchRequired | Self::HeadMoved { .. } => (Conflict),
        Self::SharedBranchRequiresRevert { .. } => (Conflict),
        Self::AtRoot | Self::AtTip | Self::InvalidLabel => (InvalidInput),
        Self::RewindBlocked(_) => (Conflict),
        Self::RecoveryRequired => (Indeterminate),
        Self::CrossBranchRefused { .. } => (Conflict),
        Self::Unavailable(_) => (Unavailable),
    }
);

/// The barrier a step's custody refusal is, if it is one.
pub(crate) fn barrier_of(denial: &StepDenial) -> Option<UndoRewindBarrier> {
    use UndoRewindBarrier as Barrier;
    match denial {
        StepDenial::Custody(cause) => match cause {
            MergeDenial::ExternalEffectCannotRewind => Some(Barrier::ExternalEffectCommitted),
            MergeDenial::AftermathCannotRewind
            | MergeDenial::AftermathUnsettled
            | MergeDenial::AftermathCustodyUnavailable
            | MergeDenial::ExternalDispatchUnsettled => Some(Barrier::AftermathUnsettled),
            MergeDenial::ObligationUnsettled => Some(Barrier::ObligationUnsettled),
            MergeDenial::WorkspaceGestureUnsettled
            | MergeDenial::WorkspaceGestureCustodyUnavailable => Some(Barrier::ActiveGroupInFlight),
            _ => None,
        },
        StepDenial::Navigation(NavigationDenial::Protection(
            worth_runtime_world::facade::BranchProtectionDenial::NavigationForbidden
            | worth_runtime_world::facade::BranchProtectionDenial::ImmutableTag,
        )) => Some(Barrier::SharedOrProtectedBranch),
        _ => None,
    }
}

/// A step refusal as the caller sees it.
pub(crate) fn from_step(denial: &StepDenial) -> UndoDenial {
    use worth_execution::report::Reportable as _;
    if matches!(
        denial,
        StepDenial::Navigation(NavigationDenial::Protection(_))
    ) && barrier_of(denial).is_none()
    {
        return UndoDenial::Unauthorized;
    }
    if let StepDenial::Navigation(NavigationDenial::CrossBranch(refusal)) = denial {
        return UndoDenial::CrossBranchRefused {
            code: refusal.code.to_string(),
        };
    }
    if matches!(
        denial,
        StepDenial::Navigation(NavigationDenial::RecoveryRequired)
    ) {
        return UndoDenial::RecoveryRequired;
    }
    match barrier_of(denial) {
        Some(UndoRewindBarrier::SharedOrProtectedBranch) => {
            UndoDenial::SharedBranchRequiresRevert { branch: None }
        }
        Some(barrier) => UndoDenial::RewindBlocked(barrier),
        None => UndoDenial::Unavailable(denial.report_code().as_str().to_owned()),
    }
}

/// A branch operation's refusal. Every authority refusal reads alike, so a
/// principal learns nothing of a branch it may not move.
pub(crate) fn from_branch(denial: BranchDenial) -> UndoDenial {
    use worth_execution::report::Reportable as _;
    match denial {
        BranchDenial::AuthenticationExpired => UndoDenial::AuthenticationExpired,
        BranchDenial::AbilityNotDeclared(_)
        | BranchDenial::AbilityDenied(_)
        | BranchDenial::Ability(_)
        | BranchDenial::DisclosureInsufficient
        | BranchDenial::HistoryNotDisclosed => UndoDenial::Unauthorized,
        BranchDenial::ForkConfined => UndoDenial::ActiveBranchRequired,
        BranchDenial::Catalog(
            worth_query_execution::facade::application_home_integration::WorthQueryBranchCatalogDenial::Reference(
                worth_runtime_world::facade::RuntimeWorldReferenceDenial::Protection(_),
            ),
        ) => UndoDenial::Unauthorized,
        denial => UndoDenial::Unavailable(denial.report_code().as_str().to_owned()),
    }
}

pub(crate) fn from_workspace(denial: SessionWorkspaceDenial) -> UndoDenial {
    use worth_execution::report::Reportable as _;
    use SessionWorkspaceDenial as Workspace;
    match denial {
        Workspace::HomeClosed => UndoDenial::HomeClosed,
        Workspace::AuthenticationExpired | Workspace::Fork(ForkDenial::AuthenticationExpired) => {
            UndoDenial::AuthenticationExpired
        }
        Workspace::ActiveBranchRequired => UndoDenial::ActiveBranchRequired,
        Workspace::InvalidLabel => UndoDenial::InvalidLabel,
        Workspace::SharedBranch => UndoDenial::SharedBranchRequiresRevert { branch: None },
        Workspace::Branch(cause) => from_branch(cause),
        Workspace::Fork(
            ForkDenial::AbilityNotDeclared(_)
            | ForkDenial::AbilityDenied(_)
            | ForkDenial::Ability(_)
            | ForkDenial::ForeignPrincipal
            | ForkDenial::NotForker
            | ForkDenial::EffectAbilityNotDeclared(_)
            | ForkDenial::EffectAbilityDenied(_),
        ) => UndoDenial::Unauthorized,
        denial @ (Workspace::Preview(_)
        | Workspace::Advancement(_)
        | Workspace::Inventory(_)
        | Workspace::Fork(
            ForkDenial::Origin(_)
            | ForkDenial::NotFound
            | ForkDenial::ForkExpired
            | ForkDenial::LeaseStillActive
            | ForkDenial::Original(_)
            | ForkDenial::OriginalClose(_)
            | ForkDenial::PostureMismatch
            | ForkDenial::DryRunOnly
            | ForkDenial::NotDryRun
            | ForkDenial::ImpersonationNotAllowed
            | ForkDenial::ForeignSession
            | ForkDenial::ClockUnavailable
            | ForkDenial::LeaseUnrepresentable
            | ForkDenial::AlreadyRunsProgram
            | ForkDenial::ProgramNotRostered
            | ForkDenial::MigrationRefused(_)
            | ForkDenial::MigrationPreparation(_)
            | ForkDenial::MigrationUnpublished
            | ForkDenial::MigrationUnsettled
            | ForkDenial::Catalog(_)
            | ForkDenial::Advancement(_)
            | ForkDenial::Branch(_)
            | ForkDenial::BranchSelection(_)
            | ForkDenial::BranchObservation(_)
            | ForkDenial::BranchInventory(_)
            | ForkDenial::BranchClose(_)
            | ForkDenial::ProgramInspection(_)
            | ForkDenial::SelectedProgram(_)
            | ForkDenial::Outbound(_)
            | ForkDenial::UnsettledBranchEffects(_),
        )) => UndoDenial::Unavailable(denial.report_code().as_str().to_owned()),
    }
}
