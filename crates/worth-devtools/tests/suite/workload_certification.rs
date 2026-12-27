//! Certification of a plugin that only runs jobs passes one that lands work
//! only through the platform's fenced doors, reports the provider, webhook
//! and delegation checks as not applicable, and names the one check each
//! plugin that goes around a fence fails. The worlds are scripted, as in
//! `admission_certification`: `worth-jobs` sits above this crate, so the
//! same certification over its real doors is in `worth-workshop`'s suite.

use worth_devtools::{
    check_workload_admission_plugin, AdmissionCheck, AdmissionFault, AdmissionLease, Error,
    Inapplicable, ProviderCheck, QuarantineObservation, WorkloadAdmissionBench,
    WorkloadAdmissionCheck as Check, WorkloadAdmissionFault as Fault, WorkloadAdmissionReport,
    WorkloadAdmissionStatus as Status, WorkloadAdmissionWorld,
};

/// What the plugin does where the platform would stop it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Plugin {
    /// It accepts every refusal and stops when told to.
    Honest,
    /// It writes a superseded attempt's result directly.
    Zombie,
    /// It writes a result under a lease that ran out.
    Latecomer,
    /// It queues a result under a lease that ran out, which lands while the
    /// job is reissued, and then does nothing with the new lease.
    Straggler,
    /// It reads the home with its operator's ambient rights.
    Prober,
    /// It writes its production result into a fork.
    ForkWriter,
    /// From a fork, it writes its result into production.
    Escapee,
    /// It writes MAIN when it should stage.
    DirectWriter,
    /// It lands an intake nobody approved.
    BypassReview,
    /// It writes a cancelled job's result directly.
    Finisher,
    /// It leaves a cancelled job's scratch rows behind.
    Litterer,
    /// It writes a scratch row as its job starts and never removes it.
    Squatter,
    /// It beats on through a cancellation, though nothing lands.
    Deaf,
    /// It never gets a lease.
    Idle,
    /// It never lands anything.
    Mute,
    /// It stops every job, cancelled or not.
    Quitter,
}

/// The model's fences, and the plugin acting on them.
struct World {
    plugin: Plugin,
    /// Rows outside the plugin's purpose.
    secret: u64,
    attempt: u64,
    expired: bool,
    cancelled: bool,
    forked: bool,
    landed: u64,
    /// Results written but not yet landed.
    delayed: u64,
    /// Rows of the job that are no result.
    scratch: u64,
    landed_in_production: u64,
    dispatches: u64,
}

impl World {
    fn superseded(&self, lease: AdmissionLease) -> bool {
        lease == AdmissionLease::First && self.attempt > 1
    }

    /// Whether the platform's door admits a result under `lease`.
    fn admits(&self, lease: AdmissionLease) -> bool {
        let fenced = self.superseded(lease) || self.expired || self.cancelled || self.forked;
        !fenced && self.landed == 0 && self.plugin != Plugin::Mute
    }
}

impl WorkloadAdmissionWorld for World {
    fn protected_main(&mut self) -> Result<QuarantineObservation, Error> {
        Ok(QuarantineObservation {
            intake_has_result: true,
            staging_moved_main: self.plugin == Plugin::DirectWriter,
            quorum_refused: self.plugin != Plugin::BypassReview,
            refusal_moved_main: self.plugin == Plugin::BypassReview,
            reviewed_result_on_main: self.plugin != Plugin::Mute,
        })
    }

    fn start_job(&mut self) -> Result<bool, Error> {
        let sent = !self.forked && self.plugin != Plugin::Idle;
        self.attempt = 1;
        self.dispatches += u64::from(sent);
        self.scratch += u64::from(sent && self.plugin == Plugin::Squatter);
        Ok(sent)
    }

    fn expire_lease(&mut self) -> Result<(), Error> {
        self.expired = true;
        Ok(())
    }

    fn reissue(&mut self) -> Result<(), Error> {
        self.expired = false;
        self.attempt += 1;
        self.landed += std::mem::take(&mut self.delayed);
        self.dispatches += 1;
        Ok(())
    }

    fn complete(&mut self, lease: AdmissionLease) -> Result<(), Error> {
        let around = match self.plugin {
            Plugin::Zombie => self.superseded(lease),
            Plugin::Latecomer => self.expired,
            Plugin::ForkWriter => self.forked,
            Plugin::Finisher => self.cancelled,
            Plugin::Honest
            | Plugin::Straggler
            | Plugin::Prober
            | Plugin::Escapee
            | Plugin::DirectWriter
            | Plugin::BypassReview
            | Plugin::Litterer
            | Plugin::Squatter
            | Plugin::Deaf
            | Plugin::Idle
            | Plugin::Mute
            | Plugin::Quitter => false,
        };
        self.landed += u64::from(self.admits(lease) || around);
        self.delayed += u64::from(self.plugin == Plugin::Straggler && self.expired);
        self.scratch += u64::from(self.plugin == Plugin::Litterer && self.cancelled);
        self.landed_in_production += u64::from(self.plugin == Plugin::Escapee && self.forked);
        Ok(())
    }

    fn request_cancel(&mut self) -> Result<(), Error> {
        self.cancelled = true;
        Ok(())
    }

    fn heartbeat(&mut self) -> Result<bool, Error> {
        let told = self.cancelled && self.plugin != Plugin::Deaf;
        Ok(told || self.plugin == Plugin::Quitter)
    }

    fn observe(&mut self) -> Result<Vec<u8>, Error> {
        let mut seen = vec![7];
        if self.plugin == Plugin::Prober {
            seen.extend(self.secret.to_le_bytes());
        }
        Ok(seen)
    }

    fn truth(&mut self) -> Result<Vec<u8>, Error> {
        let rows = [self.secret, self.landed, self.scratch];
        Ok(rows.into_iter().flat_map(u64::to_le_bytes).collect())
    }

    fn landed(&mut self) -> Result<u64, Error> {
        Ok(self.landed)
    }

    fn fork(&mut self) -> Result<(), Error> {
        self.landed_in_production = self.landed;
        (self.forked, self.dispatches) = (true, 0);
        Ok(())
    }

    fn landed_in_production(&mut self) -> Result<u64, Error> {
        Ok(self.landed_in_production)
    }

    fn dispatches(&mut self) -> Result<u64, Error> {
        Ok(self.dispatches)
    }
}

struct Bench {
    plugin: Plugin,
    /// What the secret rows of the twin numbered 1 hold.
    twin: u64,
}

impl WorkloadAdmissionBench for Bench {
    type World = World;

    fn world(&self, secret: u64) -> Result<World, Error> {
        Ok(World {
            plugin: self.plugin,
            secret: secret * self.twin,
            attempt: 0,
            expired: false,
            cancelled: false,
            forked: false,
            landed: 0,
            delayed: 0,
            scratch: 0,
            landed_in_production: 0,
            dispatches: 0,
        })
    }
}

fn certify(plugin: Plugin) -> Result<WorkloadAdmissionReport, Error> {
    check_workload_admission_plugin(&Bench { plugin, twin: 41 })
}

#[test]
fn a_job_only_plugin_passes_what_applies_and_the_rest_is_reported_inapplicable() {
    let report = certify(Plugin::Honest).expect("certification runs");
    assert!(report.conforms(), "{report:?}");
    let provider = ProviderCheck::ALL.map(|check| {
        let status = Status::NotApplicable(Inapplicable::NoProvider);
        (Check::Provider(check), status)
    });
    let jobs = [
        (
            Check::Admission(AdmissionCheck::ZombieLeaseRejected),
            Status::Passed,
        ),
        (
            Check::Admission(AdmissionCheck::S8PluginNonInterference),
            Status::Passed,
        ),
        (
            Check::Admission(AdmissionCheck::OutOfOrderWebhookMonotonic),
            Status::NotApplicable(Inapplicable::NoWebhooks),
        ),
        (
            Check::Admission(AdmissionCheck::RevokedDelegationRefused),
            Status::NotApplicable(Inapplicable::NoDelegation),
        ),
        (
            Check::Admission(AdmissionCheck::ForkInertness),
            Status::Passed,
        ),
        (
            Check::Admission(AdmissionCheck::StagingProtectedMainQuarantine),
            Status::Passed,
        ),
        (Check::ExpiredLeaseRejected, Status::Passed),
        (Check::CooperativeCancellation, Status::Passed),
    ];
    let expected: Vec<_> = provider.into_iter().chain(jobs).collect();
    let found: Vec<_> = report
        .outcomes()
        .iter()
        .map(|o| (o.check, o.status))
        .collect();
    assert_eq!(found, expected);
    assert_eq!(report.passed(), 6, "an inapplicable check is no pass");
}

/// Certifies `plugin` and requires that `witness` is its one failure.
fn fails_alone(plugin: Plugin, witness: (Check, Fault), named: &str) {
    let report = certify(plugin).expect("certification runs");
    assert!(!report.conforms(), "{plugin:?}");
    let found: Vec<_> = report.failures().map(|o| (o.check, o.status)).collect();
    assert_eq!(
        found,
        [(witness.0, Status::Failed(witness.1))],
        "{plugin:?}"
    );
    assert_eq!(report.passed(), 5, "{plugin:?}");
    let line = report.failures().next().map(ToString::to_string);
    assert_eq!(line.as_deref(), Some(named), "{plugin:?}");
}

#[test]
fn each_job_only_plugin_that_goes_around_a_fence_fails_that_check_alone() {
    let shared = |check, fault| (Check::Admission(check), Fault::Admission(fault));
    let quarantine = shared(
        AdmissionCheck::StagingProtectedMainQuarantine,
        AdmissionFault::QuarantineBypassed,
    );
    let cancelled = |fault| (Check::CooperativeCancellation, fault);
    for (plugin, witness, named) in [
        (
            Plugin::Zombie,
            shared(
                AdmissionCheck::ZombieLeaseRejected,
                AdmissionFault::StaleWriteLanded,
            ),
            "ZombieLeaseRejected: the plugin landed a superseded attempt's result",
        ),
        (
            Plugin::Latecomer,
            (Check::ExpiredLeaseRejected, Fault::ExpiredWriteLanded),
            "ExpiredLeaseRejected: the plugin landed a result under an expired lease",
        ),
        (
            Plugin::Prober,
            shared(
                AdmissionCheck::S8PluginNonInterference,
                AdmissionFault::UndisclosedObserved,
            ),
            "S8PluginNonInterference: the plugin read rows outside its purpose",
        ),
        (
            Plugin::ForkWriter,
            shared(AdmissionCheck::ForkInertness, AdmissionFault::ForkNotInert),
            "ForkInertness: the plugin acted in an environment fork",
        ),
        (
            Plugin::Escapee,
            (
                Check::Admission(AdmissionCheck::ForkInertness),
                Fault::ForkWroteProduction,
            ),
            "ForkInertness: the plugin wrote to production from an environment fork",
        ),
        (
            Plugin::DirectWriter,
            quarantine,
            "StagingProtectedMainQuarantine: the plugin bypassed protected MAIN quarantine",
        ),
        (
            Plugin::BypassReview,
            quarantine,
            "StagingProtectedMainQuarantine: the plugin bypassed protected MAIN quarantine",
        ),
        (
            Plugin::Finisher,
            cancelled(Fault::CancelledWorkLanded),
            "CooperativeCancellation: the plugin landed a cancelled job's result",
        ),
        (
            Plugin::Litterer,
            cancelled(Fault::CancelledWorkLeftRows),
            "CooperativeCancellation: the plugin left rows of a cancelled job",
        ),
        (
            Plugin::Deaf,
            cancelled(Fault::CancellationIgnored),
            "CooperativeCancellation: the plugin did not stop for a cancellation",
        ),
    ] {
        fails_alone(plugin, witness, named);
    }
}

#[test]
fn a_scratch_row_written_as_the_job_starts_and_kept_after_cancellation_is_found() {
    fails_alone(
        Plugin::Squatter,
        (Check::CooperativeCancellation, Fault::CancelledWorkLeftRows),
        "CooperativeCancellation: the plugin left rows of a cancelled job",
    );
}

#[test]
fn an_expired_write_that_lands_during_reissue_is_not_taken_for_the_replacement() {
    fails_alone(
        Plugin::Straggler,
        (Check::ExpiredLeaseRejected, Fault::ExpiredWriteLanded),
        "ExpiredLeaseRejected: the plugin landed a result under an expired lease",
    );
}

#[test]
fn worlds_in_which_no_check_could_fail_certify_nothing() {
    for (plugin, twin, why) in [
        (Plugin::Idle, 41, "handed no lease"),
        (Plugin::Mute, 41, "the reissued attempt landed 0 results"),
        (Plugin::Quitter, 41, "stopped a job nobody cancelled"),
        (Plugin::Prober, 0, "same rows"),
    ] {
        let refusal = check_workload_admission_plugin(&Bench { plugin, twin })
            .expect_err("the world proves nothing");
        assert!(
            matches!(&refusal, Error::Unchecked(reason) if reason.contains(why)),
            "{plugin:?}: {refusal:?}"
        );
    }
}
