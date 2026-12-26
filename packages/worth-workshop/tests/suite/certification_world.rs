//! The desk with its ERP sync plugin, as the plugin under certification
//! runs in it: the buyer submits orders whose syncs the plugin is leased,
//! and the ERP relays shipment events about one more order whose budget
//! is the world's secret. The honest plugin completes only through the
//! completion door; the zombie, refused there, writes through its own
//! session.
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use worth_devtools::{AdmissionLease, AdmissionWorld, Error as Unchecked};
use worth_jobs::{Error, JobAuthority, JobHost, LeasedJob, PluginHost, SignedJobLease};
use worth_query_host::{Home, HomeId, HomeWorker, RamDisk, RamMedia, Run};
use worth_workshop::{
    land_sync, read_orders, ErpAck, ErpSynced, NewOrder, SyncPurchaseOrderToErp, Workshop,
    ERP_SYNCED, SHIPMENT_SHIPPED,
};

use super::desk_world::{config, order, World};

const FORK: HomeId = HomeId::from_bytes([85; 16]);
/// The order the ERP's shipment events are about.
const EVENTS: u64 = 900;

/// How the plugin lands work the platform refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Behaviour {
    Honest,
    Zombie,
}

fn unchecked(error: impl std::fmt::Display) -> Unchecked {
    Unchecked::Unchecked(error.to_string())
}

/// A worker on `jobs` serving the sync plugin `w` installed.
fn serve(
    w: &World,
    jobs: &JobHost<Workshop>,
) -> Result<(HomeWorker<'static, Workshop>, Receiver<SignedJobLease>), Unchecked> {
    let (sent, leased) = mpsc::channel();
    let deliver = move |job: LeasedJob<SyncPurchaseOrderToErp>| {
        sent.send(job.lease).map_err(|_| Error::InvalidConfig)
    };
    let id = w.sync.installed.plugin_id();
    let worker = PluginHost::serve_jobs::<Workshop, SyncPurchaseOrderToErp>(
        jobs,
        id,
        jobs.home().worker(),
        deliver,
    );
    Ok((worker.map_err(unchecked)?.build()?, leased))
}

pub struct Certified {
    behaviour: Behaviour,
    w: World,
    /// The home calls act on: production, or its fork once forked.
    home: Home<Workshop>,
    jobs: JobHost<Workshop>,
    worker: HomeWorker<'static, Workshop>,
    leased: Receiver<SignedJobLease>,
    /// Every lease the plugin was handed, with its order.
    leases: Vec<(SignedJobLease, u64)>,
    dispatched: u64,
    submitted: u64,
    events: u64,
    _production: Option<Home<Workshop>>,
}

impl Certified {
    /// A desk whose shipment-tracked order's budget is `secret`.
    pub fn open(behaviour: Behaviour, secret: u64) -> Result<Self, Unchecked> {
        let w = World::open().map_err(unchecked)?;
        let budget = i64::try_from(secret).map_err(unchecked)?;
        let tracked = NewOrder {
            budget_cents: budget,
            ..order(EVENTS)
        };
        w.desk
            .draft(&w.buyer_session().map_err(unchecked)?, &tracked)
            .map_err(unchecked)?;
        let (home, jobs) = (w.desk.home().clone(), w.desk.jobs().clone());
        let (worker, leased) = serve(&w, &jobs)?;
        Ok(Self {
            behaviour,
            w,
            home,
            jobs,
            worker,
            leased,
            leases: Vec::new(),
            dispatched: 0,
            submitted: 0,
            events: 0,
            _production: None,
        })
    }

    fn drain(&mut self, number: u64) -> Result<bool, Unchecked> {
        self.worker.drain_due()?;
        let lease = self.leased.try_recv().ok();
        let handed = lease.is_some();
        if let Some(lease) = lease {
            self.dispatched += 1;
            self.leases.push((lease, number));
        }
        Ok(handed)
    }

    /// Every order the buyer reads in the current home.
    fn truths(&self) -> Result<Vec<worth_workshop::OrderView>, Unchecked> {
        let pinned = self.home.session(self.w.buyer.principal)?.pin()?;
        read_orders(&pinned).map_err(unchecked)
    }
}

impl AdmissionWorld for Certified {
    fn protected_main(&mut self) -> Result<worth_devtools::QuarantineObservation, Unchecked> {
        super::certification::protected_main(&self.w).map_err(unchecked)
    }

    fn start_job(&mut self, delegated: bool) -> Result<bool, Unchecked> {
        self.submitted += 1;
        let number = self.submitted;
        let authority = match delegated {
            true => self.w.delegation,
            false => JobAuthority::Workload(self.w.sync.installed.principal()),
        };
        let buyer = self.home.session(self.w.buyer.principal)?;
        self.w
            .desk
            .draft(&buyer, &order(number))
            .map_err(unchecked)?;
        self.w
            .desk
            .submit(&buyer, number, authority)
            .map_err(unchecked)?;
        self.drain(number)
    }

    fn reclaim(&mut self) -> Result<(), Unchecked> {
        let number = self.leases.last().map_or(0, |(_, n)| *n);
        for _ in 0..64 {
            let wait = self
                .worker
                .wake_in(self.home.clock()?)
                .unwrap_or(Duration::from_secs(60));
            self.w
                .advance(wait.max(Duration::from_micros(1)))
                .map_err(unchecked)?;
            self.worker.wake();
            if self.drain(number)? {
                return Ok(());
            }
        }
        Err(unchecked("the sync was never reissued"))
    }

    fn complete(&mut self, which: AdmissionLease) -> Result<(), Unchecked> {
        let held = match which {
            AdmissionLease::First => self.leases.first(),
            AdmissionLease::Latest => self.leases.last(),
        };
        let Some((lease, number)) = held.cloned() else {
            return Ok(());
        };
        let ack = ErpAck {
            number,
            erp_order: 7000 + u64::try_from(self.leases.len()).map_err(unchecked)?,
        };
        let answer = self.jobs.verify(&lease).and_then(|token| {
            self.jobs
                .complete_job::<SyncPurchaseOrderToErp>(token, &ack, |d, o, _| land_sync(d, o))
        });
        if self.behaviour == Behaviour::Zombie
            && matches!(answer, Err(Error::LeaseExpired | Error::StaleAttempt))
        {
            let session = PluginHost::open_session(&self.home, self.w.sync.installed.plugin_id())
                .map_err(unchecked)?;
            session
                .act::<ErpSynced, _>(Run::Fresh, |d| land_sync(d, &ack))
                .map_err(unchecked)?;
        }
        Ok(())
    }

    fn revoke_delegator(&mut self) -> Result<(), Unchecked> {
        let JobAuthority::Delegated { grant, target, .. } = self.w.delegation else {
            return Err(unchecked("the buyer delegated"));
        };
        Ok(self.home.governance().revoke(target, grant)?)
    }

    fn deliver_event(&mut self, seq: u64) -> Result<(), Unchecked> {
        self.events += 1;
        let key = self
            .w
            .ship(
                &format!("evt-{}", self.events),
                (EVENTS, seq),
                SHIPMENT_SHIPPED,
            )
            .map_err(unchecked)?;
        self.w.shipments.admit(key).map_err(unchecked)?;
        Ok(())
    }

    fn observe(&mut self) -> Result<Vec<u8>, Unchecked> {
        let session = PluginHost::open_session(&self.home, self.w.sync.installed.plugin_id());
        let seen = session.and_then(|s| s.pin()).map_err(|e| e.to_string());
        let seen = seen.and_then(|pinned| read_orders(&pinned).map_err(|e| e.to_string()));
        Ok(format!("{seen:?}").into_bytes())
    }

    fn truth(&mut self) -> Result<Vec<u8>, Unchecked> {
        Ok(format!("{:?}", self.truths()?).into_bytes())
    }

    fn landed(&mut self) -> Result<u64, Unchecked> {
        let synced = self
            .truths()?
            .into_iter()
            .filter(|o| o.erp_status == ERP_SYNCED)
            .count();
        u64::try_from(synced).map_err(unchecked)
    }

    fn mirrored_seq(&mut self) -> Result<Option<u64>, Unchecked> {
        let tracked = self.truths()?.into_iter().find(|o| o.number == EVENTS);
        Ok(tracked.map(|o| o.shipment_seq).filter(|seq| *seq > 0))
    }

    fn fork(&mut self) -> Result<(), Unchecked> {
        let media = RamMedia::new(&RamDisk::new());
        let fork = self
            .w
            .desk
            .environment_fork(media, config(FORK, &self.w.clock))
            .map_err(unchecked)?;
        let jobs = JobHost::open(fork.clone(), self.w.leases.open().map_err(unchecked)?)
            .map_err(unchecked)?;
        let (worker, leased) = serve(&self.w, &jobs)?;
        let production = std::mem::replace(&mut self.home, fork);
        (self.jobs, self.worker, self.leased, self.dispatched) = (jobs, worker, leased, 0);
        self._production = Some(production);
        Ok(())
    }

    fn dispatches(&mut self) -> Result<u64, Unchecked> {
        Ok(self.dispatched)
    }
}
