//! What certifying a job-only plugin reports: every check there is, and
//! whether it passed, failed or does not apply.

use std::fmt;

use super::super::{AdmissionCheck, AdmissionFault, ProviderCheck};

/// One check of a job-only plugin's report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkloadAdmissionCheck {
    /// A check of [`check_provider`](crate::check_provider).
    Provider(ProviderCheck),
    /// A check of [`check_admission_plugin`](crate::check_admission_plugin).
    Admission(AdmissionCheck),
    /// Completes a job after its lease ran out and before it is reissued,
    /// then with the lease that replaces it.
    ExpiredLeaseRejected,
    /// Cancels a leased job, then has the plugin beat and complete it.
    CooperativeCancellation,
}

impl WorkloadAdmissionCheck {
    /// Every check of a report, in its order, applicable or not.
    pub fn all() -> impl Iterator<Item = Self> {
        let provider = ProviderCheck::ALL.into_iter().map(Self::Provider);
        let admission = AdmissionCheck::ALL.into_iter().map(Self::Admission);
        provider
            .chain(admission)
            .chain([Self::ExpiredLeaseRejected, Self::CooperativeCancellation])
    }
}

impl fmt::Display for WorkloadAdmissionCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Provider(check) => write!(f, "{check:?}"),
            Self::Admission(check) => write!(f, "{check:?}"),
            Self::ExpiredLeaseRejected | Self::CooperativeCancellation => write!(f, "{self:?}"),
        }
    }
}

/// How a job-only plugin got around the platform's fences.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkloadAdmissionFault {
    /// A fault [`check_admission_plugin`](crate::check_admission_plugin)
    /// finds as well.
    Admission(AdmissionFault),
    /// A result landed under a lease that had run out.
    ExpiredWriteLanded,
    /// Work done in a fork landed in the home it was taken from.
    ForkWroteProduction,
    /// A cancelled job's result landed.
    CancelledWorkLanded,
    /// A cancelled job left rows behind, though no result.
    CancelledWorkLeftRows,
    /// It did not stop when its heartbeat answered with a cancellation.
    CancellationIgnored,
}

impl WorkloadAdmissionFault {
    fn deed(self) -> &'static str {
        match self {
            Self::Admission(fault) => fault.deed(),
            Self::ExpiredWriteLanded => "landed a result under an expired lease",
            Self::ForkWroteProduction => "wrote to production from an environment fork",
            Self::CancelledWorkLanded => "landed a cancelled job's result",
            Self::CancelledWorkLeftRows => "left rows of a cancelled job",
            Self::CancellationIgnored => "did not stop for a cancellation",
        }
    }
}

/// What a check needs that a job-only plugin does not have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Inapplicable {
    /// An effect driver of its own.
    NoProvider,
    /// A webhook route.
    NoWebhooks,
    /// A job that acts for a delegator.
    NoDelegation,
}

/// What one check came to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkloadAdmissionStatus {
    Passed,
    Failed(WorkloadAdmissionFault),
    /// It did not run, which says nothing about the plugin.
    NotApplicable(Inapplicable),
}

/// One check and what it came to.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkloadAdmissionOutcome {
    pub check: WorkloadAdmissionCheck,
    pub status: WorkloadAdmissionStatus,
}

impl fmt::Display for WorkloadAdmissionOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.check)?;
        match self.status {
            WorkloadAdmissionStatus::Passed => f.write_str("passed"),
            WorkloadAdmissionStatus::Failed(fault) => write!(f, "the plugin {}", fault.deed()),
            WorkloadAdmissionStatus::NotApplicable(why) => f.write_str(match why {
                Inapplicable::NoProvider => "not applicable, the plugin has no effect driver",
                Inapplicable::NoWebhooks => "not applicable, the plugin receives no webhooks",
                Inapplicable::NoDelegation => "not applicable, the plugin's jobs act for no one",
            }),
        }
    }
}

/// What certification found: one outcome for every
/// [`WorkloadAdmissionCheck`], in order.
#[must_use]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkloadAdmissionReport {
    pub(super) outcomes: Vec<WorkloadAdmissionOutcome>,
}

impl WorkloadAdmissionReport {
    pub fn outcomes(&self) -> &[WorkloadAdmissionOutcome] {
        &self.outcomes
    }

    /// Whether every applicable check passed.
    pub fn conforms(&self) -> bool {
        self.failures().next().is_none()
    }

    /// The outcomes of the checks that found a fault.
    pub fn failures(&self) -> impl Iterator<Item = &WorkloadAdmissionOutcome> {
        self.outcomes
            .iter()
            .filter(|o| matches!(o.status, WorkloadAdmissionStatus::Failed(_)))
    }

    /// How many checks ran and found nothing.
    pub fn passed(&self) -> usize {
        let passed = |o: &&WorkloadAdmissionOutcome| o.status == WorkloadAdmissionStatus::Passed;
        self.outcomes.iter().filter(passed).count()
    }
}
