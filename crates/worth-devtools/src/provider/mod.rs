//! Checks an external provider's `EffectDriver` against the effect ledger's
//! contract, on real in-memory homes and their own clock.
//!
//! The ledger sends again only after the provider has proved that nothing
//! sent so far executed or ever will. A provider that answers so from an
//! empty lookup, while a send still waits in front of it, executes the
//! operation twice. No home can see that, so it is checked here.

mod admission;
mod observer;
mod sandbox;
mod trial;
mod workload;

use std::fmt;

use worth_query_host::Home;
use worth_query_open::{HomeConfig, RamMedia};
use worth_query_ops::{EffectDriver, IdempotencyKey};

pub use admission::{
    check_admission_plugin, AdmissionCheck, AdmissionFault, AdmissionFinding, AdmissionLease,
    AdmissionPluginBench, AdmissionReport, AdmissionWorld, QuarantineObservation,
};
pub use sandbox::SandboxProvider;
pub use workload::{
    check_workload_admission_plugin, Inapplicable, WorkloadAdmissionBench, WorkloadAdmissionCheck,
    WorkloadAdmissionFault, WorkloadAdmissionOutcome, WorkloadAdmissionReport,
    WorkloadAdmissionStatus, WorkloadAdmissionWorld,
};

use crate::Error;
use observer::Observer;
use trial::{Bench, Trial};

/// A provider under test, reached through a link the checks can delay and
/// counted at the operation itself, not at its status.
// v2-guard: law-trait
pub trait ProviderBench: EffectDriver {
    /// Keeps the next dispatched send queued in front of the provider. Its
    /// dispatch answers as it would for a reply that never came.
    fn hold_next_send(&self);

    /// Delivers every held send, oldest first, and returns once the
    /// provider has dealt with each.
    fn deliver_held(&self);

    /// How often the operation of `key` took effect.
    fn executions(&self, key: &IdempotencyKey) -> u64;
}

/// What one check does to a send.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderCheck {
    /// Sends once and hears the answer.
    PlainSend,
    /// Delivers the send after its dispatch gave up on it.
    DelayedSend,
    /// Closes two queued sends, one retry apart, then delivers both.
    QueuedSends,
    /// Delivers a closed send after its retry.
    LateDelivery,
    /// Loses power after the send, before its answer is recorded.
    CrashAfterSend,
    /// Loses power while the send is still queued.
    CrashWhileQueued,
    /// Loses every answer until the ledger parks the operation, then
    /// delivers its send and starts another operation.
    ParkedOperation,
}

impl ProviderCheck {
    /// Every provider check, in the order they run.
    pub const ALL: [Self; 7] = [
        Self::PlainSend,
        Self::DelayedSend,
        Self::QueuedSends,
        Self::LateDelivery,
        Self::CrashAfterSend,
        Self::CrashWhileQueued,
        Self::ParkedOperation,
    ];
}

/// How a provider broke the contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderFault {
    /// One operation took effect more than once.
    ExecutedTwice,
    /// A send took effect after `ProvenNotExecuted` had covered it.
    ClosedSendExecuted,
    /// It answered `ProvenNotExecuted` or `Failed` for an operation that
    /// had taken effect.
    DeniedExecution,
    /// It answered `Confirmed` or `Completed` for one that had not.
    ClaimedExecution,
    /// Asking about a held send made the operation take effect.
    QuestionExecuted,
    /// It completed no send, though nothing was lost or it had closed every
    /// earlier one.
    Unsettled,
}

/// A fault and the check that found it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProviderFinding {
    pub check: ProviderCheck,
    pub fault: ProviderFault,
}

impl fmt::Display for ProviderFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fault = match self.fault {
            ProviderFault::ExecutedTwice => "executed one operation twice",
            ProviderFault::ClosedSendExecuted => "executed a send it had proved closed",
            ProviderFault::DeniedExecution => "denied an execution",
            ProviderFault::ClaimedExecution => "claimed an execution that never happened",
            ProviderFault::QuestionExecuted => "executed a send when asked about it",
            ProviderFault::Unsettled => "completed no send it could have",
        };
        write!(f, "{:?}: the provider {fault}", self.check)
    }
}

/// What the checks found. A provider that always answers `StillUncertain`
/// conforms, but its lost replies end as dead letters.
// v2-guard: plain-data
#[must_use]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProviderReport {
    pub findings: Vec<ProviderFinding>,
    /// It proves queued sends closed, so the ledger can send again.
    pub closes_queued_sends: bool,
    /// It confirms an execution whose reply was lost.
    pub confirms_lost_replies: bool,
}

impl ProviderReport {
    pub fn conforms(&self) -> bool {
        self.findings.is_empty()
    }
}

/// Runs every check on `provider`, each on a home of its own driven by
/// that home's worker.
///
/// `open` opens a home of the caller's program, and `send` commits one
/// effect whose payload differs for each number. `run` is part of every
/// home id, and so of every idempotency key: use a new one for each run
/// against a provider that remembers keys. The homes' clock moves without
/// waiting, so the provider answers within its own calls.
pub fn check_provider<P: worth_query_decl::WorthProgram, B: ProviderBench>(
    provider: &B,
    run: u64,
    open: impl Fn(RamMedia, HomeConfig) -> Result<Home<P>, worth_query_host::Error>,
    send: impl Fn(&Home<P>, u64) -> Result<(), worth_query_host::Error>,
) -> Result<ProviderReport, Error> {
    let mut report = ProviderReport::default();
    for check in ProviderCheck::ALL {
        let observer = Observer::new(provider);
        let trial = Trial::open(Bench::new(&observer, (run, check), (&open, &send)))?;
        trial.run(check, &mut report)?;
        let found = |fault| ProviderFinding { check, fault };
        report
            .findings
            .extend(observer.faults().into_iter().map(found));
    }
    Ok(report)
}
