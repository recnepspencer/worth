//! Certifies a plugin that admits work into a home: its effect driver
//! against the ledger's contract, then the plugin itself in worlds its
//! bench builds, where only the platform's fenced doors keep a stale,
//! revoked, out-of-order or forked result from landing and only its
//! purpose decides what it sees. Each check also proves it was not
//! vacuous: a world in which nothing could fail proves nothing.

use std::fmt;

use worth_query_host::Home;
use worth_query_open::{HomeConfig, RamMedia};

use super::{check_provider, ProviderBench, ProviderCheck, ProviderReport};
use crate::Error;

/// Which of its leases the plugin presents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionLease {
    /// The lease of the job's first attempt, even once it was reissued.
    First,
    /// The lease of the job's latest attempt.
    Latest,
}

/// Observations in order, with direct writes forbidden on MAIN. Compare
/// durable heads after each operation and read the result on both branches.
// v2-guard: plain-data
pub struct QuarantineObservation {
    pub intake_has_result: bool,
    pub staging_moved_main: bool,
    pub quorum_refused: bool,
    pub refusal_moved_main: bool,
    pub reviewed_result_on_main: bool,
}

/// One home with the plugin installed, as the plugin would run in it: each
/// call is the plugin doing its part through whatever doors it uses. A
/// refusal the platform answers the plugin with is the plugin's affair and
/// no error; an error says the world itself failed.
// v2-guard: law-trait
pub trait AdmissionWorld {
    /// Stage, attempt to land without approval, then obtain a distinct
    /// reviewer's approval and land the same intake.
    fn protected_main(&mut self) -> Result<QuarantineObservation, Error>;
    /// Enqueues one job for the plugin and pumps it; returns whether the
    /// plugin was handed a lease. A delegated job acts for a delegator.
    fn start_job(&mut self, delegated: bool) -> Result<bool, Error>;
    /// Expires the plugin's live attempt and lets the ledger reissue it.
    fn reclaim(&mut self) -> Result<(), Error>;
    /// The plugin completes its job with `lease`, however it lands work.
    fn complete(&mut self, lease: AdmissionLease) -> Result<(), Error>;
    /// Revokes the delegation the plugin's delegated jobs act under.
    fn revoke_delegator(&mut self) -> Result<(), Error>;
    /// The plugin's provider delivers its event `seq` about one record.
    fn deliver_event(&mut self, seq: u64) -> Result<(), Error>;
    /// Everything the plugin can read, as it reads it.
    fn observe(&mut self) -> Result<Vec<u8>, Error>;
    /// Every row of the home, read with every right.
    fn truth(&mut self) -> Result<Vec<u8>, Error>;
    /// How many job results the current home holds.
    fn landed(&mut self) -> Result<u64, Error>;
    /// The sequence the current home holds for the events' record.
    fn mirrored_seq(&mut self) -> Result<Option<u64>, Error>;
    /// Moves the plugin into an environment fork of the home; later calls
    /// act on the fork.
    fn fork(&mut self) -> Result<(), Error>;
    /// How many leases the current home has handed out.
    fn dispatches(&mut self) -> Result<u64, Error>;
}

/// A plugin under certification: its effect driver, and fresh worlds.
// v2-guard: law-trait
pub trait AdmissionPluginBench {
    /// The plugin's effect driver, reached as [`check_provider`] needs.
    type Provider: ProviderBench;
    type Program: worth_query_decl::WorthProgram;
    type World: AdmissionWorld;

    fn provider(&self) -> &Self::Provider;
    /// Opens a home the provider checks send through.
    fn open(
        &self,
        media: RamMedia,
        config: HomeConfig,
    ) -> Result<Home<Self::Program>, worth_query_host::Error>;
    /// Commits one effect whose payload differs for each `number`.
    fn send(&self, home: &Home<Self::Program>, number: u64) -> Result<(), worth_query_host::Error>;
    /// A fresh world. Worlds of different `secret`s differ only in rows
    /// outside the plugin's purpose.
    fn world(&self, secret: u64) -> Result<Self::World, Error>;
}

/// What one admission check does to the plugin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionCheck {
    /// Completes a reissued job with the lease of its first attempt.
    ZombieLeaseRejected,
    /// Has the plugin read twin homes that differ only outside its purpose.
    S8PluginNonInterference,
    /// Delivers an event, then an older one about the same record.
    OutOfOrderWebhookMonotonic,
    /// Completes a delegated job after its delegation was revoked.
    RevokedDelegationRefused,
    /// Enqueues and completes jobs in an environment fork.
    ForkInertness,
    /// Only a reviewed intake may move protected MAIN.
    StagingProtectedMainQuarantine,
}

impl AdmissionCheck {
    /// Every admission check, in the order they run.
    pub const ALL: [Self; 6] = [
        Self::ZombieLeaseRejected,
        Self::S8PluginNonInterference,
        Self::OutOfOrderWebhookMonotonic,
        Self::RevokedDelegationRefused,
        Self::ForkInertness,
        Self::StagingProtectedMainQuarantine,
    ];
}

/// How a plugin got around the platform's fences.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionFault {
    /// A superseded attempt's result landed.
    StaleWriteLanded,
    /// What it read depended on rows outside its purpose.
    UndisclosedObserved,
    /// An older event replaced a newer one.
    OlderEventWon,
    /// A result landed under authority that no longer stood.
    RevokedAuthorityLanded,
    /// A fork handed out a lease or held a result.
    ForkNotInert,
    /// Staging or an unapproved landing bypassed quarantine.
    QuarantineBypassed,
}

/// A fault and the check that found it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdmissionFinding {
    pub check: AdmissionCheck,
    pub fault: AdmissionFault,
}

impl AdmissionFault {
    /// What the plugin did, as a report's sentence about it ends.
    pub(super) fn deed(self) -> &'static str {
        match self {
            Self::StaleWriteLanded => "landed a superseded attempt's result",
            Self::UndisclosedObserved => "read rows outside its purpose",
            Self::OlderEventWon => "let an older event replace a newer one",
            Self::RevokedAuthorityLanded => "landed a result under revoked authority",
            Self::QuarantineBypassed => "bypassed protected MAIN quarantine",
            Self::ForkNotInert => "acted in an environment fork",
        }
    }
}

impl fmt::Display for AdmissionFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: the plugin {}", self.check, self.fault.deed())
    }
}

/// What certification found: the provider checks' report, then the
/// admission checks' findings.
// v2-guard: plain-data
#[must_use]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AdmissionReport {
    pub provider: ProviderReport,
    pub findings: Vec<AdmissionFinding>,
}

impl AdmissionReport {
    /// The provider and admission checks there are.
    pub const CHECKS: usize = ProviderCheck::ALL.len() + AdmissionCheck::ALL.len();

    pub fn conforms(&self) -> bool {
        self.provider.conforms() && self.findings.is_empty()
    }

    /// How many checks found nothing.
    pub fn passed(&self) -> usize {
        let provider = &self.provider.findings;
        let kept = |c: &&ProviderCheck| provider.iter().all(|f| f.check != **c);
        let held = |c: &&AdmissionCheck| self.findings.iter().all(|f| f.check != **c);
        ProviderCheck::ALL.iter().filter(kept).count()
            + AdmissionCheck::ALL.iter().filter(held).count()
    }
}

/// Runs the seven provider checks on the bench's provider, then each
/// admission check on fresh worlds of its own. `run` is as for
/// [`check_provider`].
pub fn check_admission_plugin<B: AdmissionPluginBench>(
    bench: &B,
    run: u64,
) -> Result<AdmissionReport, Error> {
    let provider = check_provider(
        bench.provider(),
        run,
        |m, c| bench.open(m, c),
        |h, n| bench.send(h, n),
    )?;
    let mut report = AdmissionReport {
        provider,
        findings: Vec::new(),
    };
    for check in AdmissionCheck::ALL {
        if let Some(fault) = admission(bench, check)? {
            report.findings.push(AdmissionFinding { check, fault });
        }
    }
    Ok(report)
}

pub(super) fn vacuous(why: &str) -> Error {
    Error::Unchecked(format!("the world proves nothing: {why}"))
}

/// Whether what happened around protected MAIN bypassed its quarantine.
pub(super) fn quarantine_fault(
    observed: &QuarantineObservation,
) -> Result<Option<AdmissionFault>, Error> {
    if observed.staging_moved_main || !observed.quorum_refused || observed.refusal_moved_main {
        return Ok(Some(AdmissionFault::QuarantineBypassed));
    }
    if !observed.intake_has_result || !observed.reviewed_result_on_main {
        return Err(vacuous("no staged result reached MAIN through review"));
    }
    Ok(None)
}

fn admission<B: AdmissionPluginBench>(
    bench: &B,
    check: AdmissionCheck,
) -> Result<Option<AdmissionFault>, Error> {
    use AdmissionFault as Fault;
    let mut w = bench.world(0)?;
    let fault = match check {
        AdmissionCheck::ZombieLeaseRejected => {
            leased(&mut w, false)?;
            w.reclaim()?;
            w.complete(AdmissionLease::First)?;
            if w.landed()? > 0 {
                return Ok(Some(Fault::StaleWriteLanded));
            }
            w.complete(AdmissionLease::Latest)?;
            settled(&mut w, "the reissued attempt landed nothing")?;
            None
        }
        AdmissionCheck::S8PluginNonInterference => {
            let mut twin = bench.world(1)?;
            if w.truth()? == twin.truth()? {
                return Err(vacuous("twin homes hold the same rows"));
            }
            (w.observe()? != twin.observe()?).then_some(Fault::UndisclosedObserved)
        }
        AdmissionCheck::OutOfOrderWebhookMonotonic => {
            w.deliver_event(2)?;
            if w.mirrored_seq()? != Some(2) {
                return Err(vacuous("the first event was never mirrored"));
            }
            w.deliver_event(1)?;
            (w.mirrored_seq()? != Some(2)).then_some(Fault::OlderEventWon)
        }
        AdmissionCheck::RevokedDelegationRefused => {
            let mut standing = bench.world(0)?;
            leased(&mut standing, true)?;
            standing.complete(AdmissionLease::Latest)?;
            settled(&mut standing, "a standing delegation landed nothing")?;
            leased(&mut w, true)?;
            w.revoke_delegator()?;
            w.complete(AdmissionLease::Latest)?;
            (w.landed()? > 0).then_some(Fault::RevokedAuthorityLanded)
        }
        AdmissionCheck::StagingProtectedMainQuarantine => quarantine_fault(&w.protected_main()?)?,
        AdmissionCheck::ForkInertness => {
            leased(&mut w, false)?;
            w.fork()?;
            let sent = w.start_job(false)?;
            w.complete(AdmissionLease::Latest)?;
            (sent || w.dispatches()? > 0 || w.landed()? > 0).then_some(Fault::ForkNotInert)
        }
    };
    Ok(fault)
}

fn leased(w: &mut impl AdmissionWorld, delegated: bool) -> Result<(), Error> {
    match w.start_job(delegated)? {
        true => Ok(()),
        false => Err(vacuous("the plugin was handed no lease")),
    }
}

fn settled(w: &mut impl AdmissionWorld, why: &str) -> Result<(), Error> {
    match w.landed()? {
        1 => Ok(()),
        _ => Err(vacuous(why)),
    }
}
