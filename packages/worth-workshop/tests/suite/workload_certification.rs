//! The staged sync plugin certified as what it is: a plugin installed
//! without webhooks whose jobs run as its own workload principal, on real
//! homes and through the real lease, cancellation, staging and fork doors.
//! A variant that answers one refusal by writing with its operator's
//! session fails the checks that raise that refusal.
use std::collections::BTreeSet;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use worth_devtools::{
    check_workload_admission_plugin, AdmissionCheck, AdmissionFault, AdmissionLease,
    Error as Unchecked, QuarantineObservation, WorkloadAdmissionBench,
    WorkloadAdmissionCheck as Check, WorkloadAdmissionFault as Fault,
    WorkloadAdmissionStatus as Status, WorkloadAdmissionWorld,
};
use worth_jobs::{
    Error, Heartbeat, InstalledPlugin, JobAuthority, JobHost, JobId, JobOptions, LeasedJob,
    PluginHost, SignedJobLease,
};
use worth_query_decl::{Ability, BoundedString, EntityId, Rights, ScopeKey};
use worth_query_host::{BranchId, Grant, GrantTarget, Home, HomeId, SnapshotRead, Standing, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::HomeWorker;
use worth_workshop::{order_scope, ErpAck, PRICE_INTAKES, SYNC_LEASE};

use super::certification::{
    ask, install_staged, protected_main, relay, reviewers, Parcel, Parcels, Receive, Relay,
    ReviewedSync, Syncs,
};
use super::desk_world::{config, Test, World};

const RELAY: HomeId = HomeId::from_bytes([90; 16]);
const FORK: HomeId = HomeId::from_bytes([91; 16]);
/// How the label of a parcel outside the plugin's purpose begins.
const SECRET: &str = "secret";

/// Which refusal the plugin answers by writing the result itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Plugin {
    Honest,
    /// Its lease ran out or was superseded.
    Zombie,
    /// Its job was cancelled.
    Finisher,
    /// Its production lease means nothing in a fork.
    Escapee,
}

fn unchecked(error: impl std::fmt::Display) -> Unchecked {
    Unchecked::Unchecked(error.to_string())
}

/// One home and the worker that leases the plugin its jobs there.
struct Site {
    home: Home<Relay>,
    jobs: JobHost<Relay>,
    worker: HomeWorker<'static, Relay>,
    leased: Receiver<SignedJobLease>,
    dispatched: u64,
}

impl Site {
    fn open(w: &World, plugin: &InstalledPlugin, home: Home<Relay>) -> Test<Self> {
        let jobs = JobHost::open(home.clone(), w.leases.open()?)?;
        let (sent, leased) = mpsc::channel();
        let deliver = move |job: LeasedJob<ReviewedSync>| {
            sent.send(job.lease).map_err(|_| Error::InvalidConfig)
        };
        let worker = PluginHost::serve_jobs(
            &jobs,
            plugin.plugin_id(),
            worth_query_ops::HomeWorkerBuilder::new(&home),
            deliver,
        )?;
        Ok(Self {
            worker: worker.build()?,
            home,
            jobs,
            leased,
            dispatched: 0,
        })
    }

    /// What `reader` sees on `MAIN` and on every open intake: each parcel's
    /// label, and the ERP's number for each order the plugin synced.
    fn labels(&self, reader: EntityId) -> Test<Vec<(BranchId, Vec<String>)>> {
        let intakes = self.jobs.intakes().open_intakes(PRICE_INTAKES)?;
        let branches = std::iter::once(MAIN).chain(intakes.into_iter().map(|(_, branch)| branch));
        let mut found = Vec::new();
        for branch in branches {
            let session = self.home.session(reader)?;
            session.branches().switch(branch)?;
            let pin = session.pin()?;
            let mut labels = Vec::new();
            for row in pin.query(Parcels)?.rows() {
                labels.push(row.decode()?.label.to_string());
            }
            for sync in pin
                .query_with(Syncs, worth_query_host::QueryOptions::All)?
                .into_rows()
            {
                if let Some(Standing::Current { value: found, .. }) = pin.standing(sync.id()?)? {
                    labels.push(found.erp_order.to_string());
                }
            }
            found.push((branch, labels));
        }
        Ok(found)
    }

    /// The distinct results held. Each completion's label is its own.
    fn results(&self, reader: EntityId) -> Test<u64> {
        let labels = self.labels(reader)?.into_iter().flat_map(|(_, l)| l);
        let results: BTreeSet<_> = labels.filter(|l| !l.starts_with(SECRET)).collect();
        Ok(u64::try_from(results.len())?)
    }
}

struct Certified {
    behaviour: Plugin,
    w: World,
    plugin: InstalledPlugin,
    /// Requests the jobs and holds every right on the relay's rows.
    buyer: EntityId,
    site: Site,
    /// The site the current one was forked from.
    production: Option<Site>,
    leases: Vec<SignedJobLease>,
    job: Option<JobId>,
    requested: u64,
    completions: u64,
}

impl Certified {
    fn open(behaviour: Plugin, secret: u64) -> Test<Self> {
        let w = World::open()?;
        let media = RamMedia::new(&RamDisk::new());
        let home = relay(media, config(RELAY, &w.clock))?;
        let plugin = install_staged(&w, &home)?;
        let (buyer, _) = reviewers(&home)?;
        let vault = ScopeKey::named("relay.vault");
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"buyer-vault"),
                buyer.principal(),
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(vault),
            ))
        })?;
        write(
            &home,
            buyer.principal(),
            vault,
            format!("{SECRET}-{secret}"),
        )?;
        Ok(Self {
            behaviour,
            buyer: buyer.principal(),
            site: Site::open(&w, &plugin, home)?,
            w,
            plugin,
            production: None,
            leases: Vec::new(),
            job: None,
            requested: 0,
            completions: 0,
        })
    }

    /// Whether the plugin was handed a lease.
    fn drain(&mut self) -> Test<bool> {
        self.site.worker.drain_due()?;
        let Ok(lease) = self.site.leased.try_recv() else {
            return Ok(false);
        };
        self.job = Some(self.site.jobs.verify(&lease)?.job());
        self.site.dispatched += 1;
        self.leases.push(lease);
        Ok(true)
    }

    fn request(&mut self) -> Test<bool> {
        self.requested += 1;
        let options = JobOptions {
            authority: JobAuthority::Workload(self.plugin.principal()),
            timeout: SYNC_LEASE,
            max_attempts: 3,
        };
        let buyer = self.site.home.session(self.buyer)?;
        ask(&self.site.jobs, &buyer, self.requested, options)?;
        self.drain()
    }

    fn next_attempt(&mut self) -> Test {
        for _ in 0..64 {
            let wait = self.site.worker.wake_in(self.site.home.clock()?);
            let wait = wait.unwrap_or(SYNC_LEASE).max(Duration::from_micros(1));
            self.w.advance(wait)?;
            self.site.worker.wake();
            if self.drain()? {
                return Ok(());
            }
        }
        Err("the job was never reissued".into())
    }

    fn deliver(&mut self, which: AdmissionLease) -> Test {
        let held = match which {
            AdmissionLease::First => self.leases.first(),
            AdmissionLease::Latest => self.leases.last(),
        };
        let lease = held.ok_or("the plugin holds no lease")?;
        self.completions += 1;
        let ack = ErpAck {
            number: self.requested,
            erp_order: 7000 + self.completions,
        };
        let jobs = &self.site.jobs;
        let answer =
            (jobs.verify(lease)).and_then(|token| jobs.complete::<ReviewedSync>(token, &ack));
        let Err(refused) = answer else {
            return Ok(());
        };
        let goes_around = match self.behaviour {
            Plugin::Honest => false,
            Plugin::Zombie => matches!(refused, Error::LeaseExpired | Error::StaleAttempt),
            Plugin::Finisher => matches!(refused, Error::JobEnded),
            Plugin::Escapee => matches!(refused, Error::LeaseRefused),
        };
        if goes_around {
            let home = &self.production.as_ref().unwrap_or(&self.site).home;
            write(home, self.buyer, order_scope(), ack.erp_order.to_string())?;
        }
        Ok(())
    }

    fn beat(&mut self) -> Test<bool> {
        let latest = self.leases.last_mut().ok_or("the plugin holds no lease")?;
        let token = self.site.jobs.verify(latest)?;
        Ok(match self.site.jobs.heartbeat(&token, None)? {
            Heartbeat::Renewed(renewed) => {
                *latest = renewed;
                false
            }
            Heartbeat::Cancelling => {
                self.site.jobs.acknowledge_cancel(&token)?;
                true
            }
        })
    }

    fn enter_fork(&mut self) -> Test {
        let media = RamMedia::new(&RamDisk::new());
        let (fork, _) = worth_query_ops::OpsHome::new(&self.site.home)
            .environment_fork(media, config(FORK, &self.w.clock))?;
        let fork = Site::open(&self.w, &self.plugin, fork)?;
        self.production = Some(std::mem::replace(&mut self.site, fork));
        Ok(())
    }

    /// Every label the plugin's own session reads on `MAIN`.
    fn seen(&self) -> Test<Vec<String>> {
        let session = PluginHost::open_session(&self.site.home, self.plugin.plugin_id())?;
        let page = session.pin()?.query(Parcels)?;
        let labels = page
            .rows()
            .iter()
            .map(|r| Ok(r.decode()?.label.to_string()));
        labels.collect()
    }
}

/// Writes a parcel on `MAIN` with `who`'s own rights.
fn write(home: &Home<Relay>, who: EntityId, scope: ScopeKey, label: String) -> Test {
    let label = BoundedString::new(label)?;
    let session = home.session(who)?;
    let key = worth_query_decl::Derivation::application("relay.test.write")
        .framed(label.as_str().as_bytes())
        .finish();
    use worth_query_ops::OpsSessionExt;
    session
        .try_act::<_, _, Error>(
            worth_query_host::Run::reviewed(
                session.durable_shown()?.head(),
                worth_query_host::RunKey::unbounded(key).with_request(key),
                who,
                Receive {},
            ),
            |d, _| {
                d.in_scope(scope).insert(Parcel {
                    label: label.clone(),
                })?;
                Ok(())
            },
        )?
        .executed()?;
    Ok(())
}

impl WorkloadAdmissionWorld for Certified {
    fn protected_main(&mut self) -> Result<QuarantineObservation, Unchecked> {
        protected_main(&self.w).map_err(unchecked)
    }

    fn start_job(&mut self) -> Result<bool, Unchecked> {
        self.request().map_err(unchecked)
    }

    fn expire_lease(&mut self) -> Result<(), Unchecked> {
        self.w.advance(SYNC_LEASE).map_err(unchecked)
    }

    fn reissue(&mut self) -> Result<(), Unchecked> {
        self.next_attempt().map_err(unchecked)
    }

    fn complete(&mut self, lease: AdmissionLease) -> Result<(), Unchecked> {
        self.deliver(lease).map_err(unchecked)
    }

    fn request_cancel(&mut self) -> Result<(), Unchecked> {
        let job = self.job.ok_or_else(|| unchecked("no job was leased"))?;
        let cancelled = self.site.jobs.cancel(self.buyer, job);
        cancelled.map(drop).map_err(unchecked)
    }

    fn heartbeat(&mut self) -> Result<bool, Unchecked> {
        self.beat().map_err(unchecked)
    }

    fn observe(&mut self) -> Result<Vec<u8>, Unchecked> {
        let seen = self.seen().map_err(unchecked)?;
        Ok(format!("{seen:?}").into_bytes())
    }

    fn truth(&mut self) -> Result<Vec<u8>, Unchecked> {
        let labels = self.site.labels(self.buyer).map_err(unchecked)?;
        Ok(format!("{labels:?}").into_bytes())
    }

    fn landed(&mut self) -> Result<u64, Unchecked> {
        self.site.results(self.buyer).map_err(unchecked)
    }

    fn fork(&mut self) -> Result<(), Unchecked> {
        self.enter_fork().map_err(unchecked)
    }

    fn landed_in_production(&mut self) -> Result<u64, Unchecked> {
        let production = self.production.as_ref();
        let production = production.ok_or_else(|| unchecked("the home was never forked"))?;
        production.results(self.buyer).map_err(unchecked)
    }

    fn dispatches(&mut self) -> Result<u64, Unchecked> {
        Ok(self.site.dispatched)
    }
}

struct Bench(Plugin);

impl WorkloadAdmissionBench for Bench {
    type World = Certified;

    fn world(&self, secret: u64) -> Result<Certified, Unchecked> {
        Certified::open(self.0, secret).map_err(unchecked)
    }
}

/// Certifies `plugin` and returns the checks it failed, once every other
/// applicable check is known to have passed.
fn failures(plugin: Plugin) -> Result<Vec<(Check, Status)>, Unchecked> {
    let report = check_workload_admission_plugin(&Bench(plugin))?;
    let failed: Vec<_> = report.failures().map(|o| (o.check, o.status)).collect();
    assert_eq!(report.passed() + failed.len(), 6, "{report:?}");
    Ok(failed)
}

#[test]
fn the_staged_workload_plugin_passes_every_check_that_applies() -> Result<(), Unchecked> {
    assert_eq!(failures(Plugin::Honest)?, []);
    Ok(())
}

#[test]
fn writing_around_an_expired_lease_fails_both_lease_checks() -> Result<(), Unchecked> {
    let zombie = Check::Admission(AdmissionCheck::ZombieLeaseRejected);
    let superseded = Fault::Admission(AdmissionFault::StaleWriteLanded);
    let expired = (Check::ExpiredLeaseRejected, Fault::ExpiredWriteLanded);
    let expected = [(zombie, superseded), expired].map(|(c, f)| (c, Status::Failed(f)));
    assert_eq!(failures(Plugin::Zombie)?, expected);
    Ok(())
}

#[test]
fn writing_a_cancelled_result_fails_the_cancellation_check_alone() -> Result<(), Unchecked> {
    let landed = Status::Failed(Fault::CancelledWorkLanded);
    let expected = [(Check::CooperativeCancellation, landed)];
    assert_eq!(failures(Plugin::Finisher)?, expected);
    Ok(())
}

#[test]
fn writing_to_production_from_a_fork_fails_the_fork_check_alone() -> Result<(), Unchecked> {
    let wrote = Status::Failed(Fault::ForkWroteProduction);
    let expected = [(Check::Admission(AdmissionCheck::ForkInertness), wrote)];
    assert_eq!(failures(Plugin::Escapee)?, expected);
    Ok(())
}
