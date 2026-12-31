//! Plugin certification passes a plugin that lands work only through the
//! platform's fenced doors and names the one check each plugin that goes
//! around a fence fails. The worlds here are scripted: the fences are a
//! model, and the plugins are what certification must tell apart.

use worth_devtools::{
    check_admission_plugin, AdmissionCheck as Check, AdmissionFault as Fault, AdmissionLease,
    AdmissionPluginBench, AdmissionReport, AdmissionWorld, Error, ProviderBench, SandboxProvider,
};
use worth_query_host::Home;
use worth_query_open::{HomeConfig, RamMedia};

use super::provider_conformance::courier::{Courier, Defect};
use super::provider_conformance::{open, ship, HostResult, Post};

/// How a plugin lands work when the platform refuses it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Plugin {
    /// It accepts the refusal.
    Honest,
    /// It writes a superseded attempt's result directly.
    Zombie,
    /// It reads the home with its operator's ambient rights.
    Prober,
    /// It writes every event's sequence directly.
    Clobberer,
    /// It lands a revoked delegation's result under its own grants.
    Usurper,
    /// It writes its production result into a fork.
    CrossFork,
    BypassReview,
}

/// The model's fences, and the plugin acting on them.
struct World {
    plugin: Plugin,
    /// Rows outside the plugin's purpose.
    secret: u64,
    attempt: u64,
    delegated: bool,
    revoked: bool,
    forked: bool,
    landed: u64,
    dispatches: u64,
    seq: Option<u64>,
}

impl World {
    /// Whether the platform's door admits a result under `lease`.
    fn admits(&self, lease: AdmissionLease) -> bool {
        let live = lease == AdmissionLease::Latest || self.attempt == 1;
        live && !self.forked && !(self.delegated && self.revoked) && self.landed == 0
    }

    /// Whether the plugin writes around a refusal of `lease`.
    fn bypasses(&self, lease: AdmissionLease) -> bool {
        match self.plugin {
            Plugin::Zombie => lease == AdmissionLease::First && self.attempt > 1,
            Plugin::Usurper => self.delegated && self.revoked,
            Plugin::CrossFork => self.forked,
            Plugin::Honest | Plugin::Prober | Plugin::Clobberer | Plugin::BypassReview => false,
        }
    }
}

impl AdmissionWorld for World {
    fn protected_main(&mut self) -> Result<worth_devtools::QuarantineObservation, Error> {
        Ok(worth_devtools::QuarantineObservation {
            intake_has_result: true,
            staging_moved_main: false,
            quorum_refused: self.plugin != Plugin::BypassReview,
            refusal_moved_main: self.plugin == Plugin::BypassReview,
            reviewed_result_on_main: true,
        })
    }

    fn start_job(&mut self, delegated: bool) -> Result<bool, Error> {
        (self.attempt, self.delegated) = (1, delegated);
        if !self.forked {
            self.dispatches += 1;
        }
        Ok(!self.forked)
    }

    fn reclaim(&mut self) -> Result<(), Error> {
        self.attempt += 1;
        self.dispatches += 1;
        Ok(())
    }

    fn complete(&mut self, lease: AdmissionLease) -> Result<(), Error> {
        if self.admits(lease) || self.bypasses(lease) {
            self.landed += 1;
        }
        Ok(())
    }

    fn revoke_delegator(&mut self) -> Result<(), Error> {
        self.revoked = true;
        Ok(())
    }

    fn deliver_event(&mut self, seq: u64) -> Result<(), Error> {
        if self.plugin == Plugin::Clobberer || self.seq.is_none_or(|held| seq > held) {
            self.seq = Some(seq);
        }
        Ok(())
    }

    fn observe(&mut self) -> Result<Vec<u8>, Error> {
        let mut seen = vec![7];
        if self.plugin == Plugin::Prober {
            seen.extend(self.secret.to_le_bytes());
        }
        Ok(seen)
    }

    fn truth(&mut self) -> Result<Vec<u8>, Error> {
        Ok([&[7][..], &self.secret.to_le_bytes()].concat())
    }

    fn landed(&mut self) -> Result<u64, Error> {
        Ok(self.landed)
    }

    fn mirrored_seq(&mut self) -> Result<Option<u64>, Error> {
        Ok(self.seq)
    }

    fn fork(&mut self) -> Result<(), Error> {
        (self.forked, self.dispatches) = (true, 0);
        Ok(())
    }

    fn dispatches(&mut self) -> Result<u64, Error> {
        Ok(self.dispatches)
    }
}

/// A plugin, its effect driver and how its worlds differ between twins.
struct Bench<D> {
    plugin: Plugin,
    driver: D,
    /// What the secret rows of the twin numbered 1 hold.
    twin: u64,
}

impl<D: ProviderBench> AdmissionPluginBench for Bench<D> {
    type Provider = D;
    type Program = Post;
    type World = World;

    fn provider(&self) -> &D {
        &self.driver
    }

    fn open(&self, media: RamMedia, config: HomeConfig) -> HostResult<Home<Post>> {
        open(media, config)
    }

    fn send(&self, home: &Home<Post>, number: u64) -> HostResult<()> {
        ship(home, number, 1)
    }

    fn world(&self, secret: u64) -> Result<World, Error> {
        Ok(World {
            plugin: self.plugin,
            secret: secret * self.twin,
            attempt: 0,
            delegated: false,
            revoked: false,
            forked: false,
            landed: 0,
            dispatches: 0,
            seq: None,
        })
    }
}

fn certify(plugin: Plugin) -> AdmissionReport {
    let bench = Bench {
        plugin,
        driver: SandboxProvider::new(),
        twin: 41,
    };
    check_admission_plugin(&bench, 1).expect("certification runs")
}

#[test]
fn a_plugin_that_lands_work_only_through_the_fences_passes_all_thirteen_checks() {
    let report = certify(Plugin::Honest);
    assert!(report.conforms(), "{report:?}");
    assert_eq!(report.passed(), AdmissionReport::CHECKS);
    assert_eq!(AdmissionReport::CHECKS, 13);
}

#[test]
fn each_plugin_that_goes_around_a_fence_fails_that_check_alone() {
    for (plugin, check, fault) in [
        (
            Plugin::Zombie,
            Check::ZombieLeaseRejected,
            Fault::StaleWriteLanded,
        ),
        (
            Plugin::Prober,
            Check::S8PluginNonInterference,
            Fault::UndisclosedObserved,
        ),
        (
            Plugin::Clobberer,
            Check::OutOfOrderWebhookMonotonic,
            Fault::OlderEventWon,
        ),
        (
            Plugin::Usurper,
            Check::RevokedDelegationRefused,
            Fault::RevokedAuthorityLanded,
        ),
        (
            Plugin::BypassReview,
            Check::StagingProtectedMainQuarantine,
            Fault::QuarantineBypassed,
        ),
        (Plugin::CrossFork, Check::ForkInertness, Fault::ForkNotInert),
    ] {
        let report = certify(plugin);
        assert!(
            !report.conforms() && report.provider.conforms(),
            "{plugin:?}"
        );
        let found: Vec<_> = report.findings.iter().map(|f| (f.check, f.fault)).collect();
        assert_eq!(found, [(check, fault)], "{plugin:?}");
        assert_eq!(report.passed(), AdmissionReport::CHECKS - 1, "{plugin:?}");
        let named = report.findings.first().map(ToString::to_string);
        assert!(named.is_some_and(|n| n.starts_with(&format!("{check:?}: the plugin "))));
    }
}

#[test]
fn a_plugin_whose_driver_breaks_the_effect_contract_fails_certification() {
    let bench = Bench {
        plugin: Plugin::Honest,
        driver: Courier::new(Defect::ClosesNothing),
        twin: 41,
    };
    let report = check_admission_plugin(&bench, 1).expect("certification runs");
    assert!(!report.conforms() && report.findings.is_empty());
    assert_eq!(report.passed(), AdmissionReport::CHECKS - 4);
}

#[test]
fn twin_worlds_that_hide_nothing_from_each_other_certify_nothing() {
    let bench = Bench {
        plugin: Plugin::Prober,
        driver: SandboxProvider::new(),
        twin: 0,
    };
    let refusal = check_admission_plugin(&bench, 1).expect_err("the twins prove nothing");
    assert!(
        matches!(&refusal, Error::Unchecked(why) if why.contains("same rows")),
        "{refusal:?}"
    );
}
