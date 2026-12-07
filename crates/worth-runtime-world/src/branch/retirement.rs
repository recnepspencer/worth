/// Typed stops for product-reference retirement. Retirement
/// never cascades into a component-owner branch deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeWorldBranchRetirementDenial {
    StaleIncarnation,
    OwnerUnavailable,
    AlreadyRetired,
    CapacityExhausted,
    /// The branch's protection forbids ending it.
    Protection(super::BranchProtectionDenial),
    Request(worth_execution::WorkCeilingDenial),
    /// The request stopped after submission, so the branch remains fenced
    /// until recovery decides the fate of the original journal frame.
    PendingRequest(worth_execution::WorkCeilingDenial),
    /// The installed cross-branch admission refused the retirement.
    CrossBranchRefused,
}

use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

impl std::fmt::Display for RuntimeWorldBranchRetirementDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.diagnostic_summary())
    }
}

impl std::error::Error for RuntimeWorldBranchRetirementDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Request(cause) | Self::PendingRequest(cause) => Some(cause),
            Self::Protection(cause) => Some(cause),
            _ => None,
        }
    }
}

impl Reportable for RuntimeWorldBranchRetirementDenial {
    fn denial_class(&self) -> DenialClass {
        match self {
            Self::StaleIncarnation | Self::AlreadyRetired => DenialClass::Conflict,
            Self::OwnerUnavailable => DenialClass::Unavailable,
            Self::CapacityExhausted => DenialClass::Exhausted,
            Self::Request(cause) => cause.denial_class(),
            Self::Protection(cause) => cause.denial_class(),
            Self::PendingRequest(_) => DenialClass::Indeterminate,
            Self::CrossBranchRefused => DenialClass::Invariant,
        }
    }

    fn disposition(&self) -> Disposition {
        match self {
            Self::StaleIncarnation | Self::OwnerUnavailable => {
                Disposition::Retry(RetryHint::WithFreshAuthority)
            }
            Self::AlreadyRetired | Self::CapacityExhausted => Disposition::Final,
            Self::Request(cause) => cause.disposition(),
            Self::Protection(cause) => cause.disposition(),
            Self::PendingRequest(_) => Disposition::Escalate,
            Self::CrossBranchRefused => Disposition::Final,
        }
    }

    fn report_code(&self) -> ReportCode {
        match self {
            Self::StaleIncarnation => ReportCode::new("world.branch_retirement.stale_incarnation")
                .expect("static report code"),
            Self::OwnerUnavailable => ReportCode::new("world.branch_retirement.owner_unavailable")
                .expect("static report code"),
            Self::AlreadyRetired => ReportCode::new("world.branch_retirement.already_retired")
                .expect("static report code"),
            Self::CapacityExhausted => {
                ReportCode::new("world.branch_retirement.capacity_exhausted")
                    .expect("static report code")
            }
            Self::Request(cause) => cause.report_code(),
            Self::Protection(cause) => cause.report_code(),
            Self::CrossBranchRefused => {
                ReportCode::new("world.branch_retirement.cross_branch_refused")
                    .expect("static report code")
            }
            Self::PendingRequest(_) => ReportCode::new("world.branch_retirement.pending_request")
                .expect("static report code"),
        }
    }

    fn diagnostic_summary(&self) -> &'static str {
        match self {
            Self::StaleIncarnation => "The branch selection belongs to a stale incarnation.",
            Self::OwnerUnavailable => "The World owner is unavailable.",
            Self::AlreadyRetired => "The product branch is already retired.",
            Self::CapacityExhausted => "The World branch retirement capacity is exhausted.",
            Self::Protection(cause) => cause.diagnostic_summary(),
            Self::Request(_) => "The execution request did not complete branch retirement.",
            Self::PendingRequest(_) => "Recovery must settle the submitted branch retirement.",
            Self::CrossBranchRefused => "The installed cross-branch admission refused retirement.",
        }
    }
}
