//! Forks are inert to the ERP: an environment fork of the desk dispatches
//! no sync it inherited or was asked for and refuses production's lease,
//! a lease of one home is refused by another however alike their keys,
//! and an environment branch asks nothing of it at all.
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;
use worth_workshop::PurchaseOrder;

use worth_jobs::{Error, JobHost, LeasedJob, PluginHost};
use worth_query_host::{HomeId, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_workshop::{SyncPurchaseOrderToErp, Workshop, SYNC_LEASE};

use super::desk_world::{config, order, Test, World, ORDER};

const FORK: HomeId = HomeId::from_bytes([83; 16]);
const STAGING: HomeId = HomeId::from_bytes([84; 16]);

#[test]
fn an_environment_fork_dispatches_nothing_and_refuses_production_leases() -> Test {
    let w = World::open()?;
    w.submit(ORDER)?;
    let (mut worker, leases) = w.worker()?;
    worker.drain_due()?;
    let lease = leases.try_recv()?;
    let media = RamMedia::new(&RamDisk::new());
    let fork = w.desk.environment_fork(media, config(FORK, &w.clock))?;
    let jobs = JobHost::open(fork.clone(), w.leases.open()?)?;
    assert!(matches!(jobs.verify(&lease), Err(Error::LeaseRefused)));
    // Production completes the lease it handed out, the fork aside.
    assert_eq!(w.complete(&lease, ORDER, 7001)?.status, 200);
    let (sent, forked) = mpsc::channel();
    let deliver = move |job: LeasedJob<SyncPurchaseOrderToErp>| {
        sent.send(job.lease).map_err(|_| Error::InvalidConfig)
    };
    let id = w.sync.installed.plugin_id();
    let mut fork_worker = PluginHost::serve_jobs::<Workshop, SyncPurchaseOrderToErp>(
        &jobs,
        id,
        worth_query_ops::HomeWorkerBuilder::new(&fork),
        deliver,
    )?
    .build()?;
    // The buyer, at home in the fork too, submits another order there.
    let buyer = fork.session(w.buyer.principal)?;
    w.desk.draft(&buyer, &order(ORDER + 1))?;
    worth_workshop::PurchaseDesk::submit(&buyer, ORDER + 1, w.delegation)?;
    for _ in 0..4 {
        fork_worker.drain_due()?;
        w.advance(SYNC_LEASE + Duration::from_secs(1))?;
        fork_worker.wake();
    }
    assert!(forked.try_recv().is_err(), "the fork dispatched nothing");
    let buyer = fork.session(w.buyer.principal)?;
    let inherited = w.desk.order(&buyer, ORDER)?.ok_or("the fork's order")?;
    assert_eq!(inherited.erp_order, 0, "nor landed production's");
    Ok(())
}

#[test]
fn a_lease_of_one_home_is_refused_by_another_both_ways() -> Test {
    let production = World::open()?;
    let clock = Arc::clone(&production.clock);
    let staging = World::open_as(STAGING, clock, Arc::clone(&production.leases))?;
    let mut held = Vec::new();
    for w in [&production, &staging] {
        w.submit(ORDER)?;
        let (mut worker, leases) = w.worker()?;
        worker.drain_due()?;
        held.push(leases.try_recv()?);
    }
    let [ours, theirs] = &held[..] else {
        return Err("a lease from each home".into());
    };
    assert_eq!(production.complete(theirs, ORDER, 1)?.status, 401);
    assert_eq!(staging.complete(ours, ORDER, 1)?.status, 401);
    assert_eq!(production.order(ORDER)?.erp_order, 0);
    assert_eq!(staging.order(ORDER)?.erp_order, 0);
    assert_eq!(production.complete(ours, ORDER, 7001)?.status, 200);
    Ok(())
}

#[test]
fn an_environment_branch_asks_for_no_sync() -> Test {
    let w = World::open()?;
    w.draft(ORDER)?;
    let buyer = w.buyer_session()?;
    let env =
        worth_query_ops::OpsHome::new(w.desk.home()).fork_environment(&buyer, "env/what-if")?;
    buyer.branches().switch(env)?;
    let refused = worth_workshop::PurchaseDesk::submit(&buyer, ORDER, w.delegation);
    assert!(refused.is_err(), "{refused:?}");
    let pinned = buyer.pin()?;
    assert_eq!(
        pinned.view(PurchaseOrder::at(ORDER)?)?.erp_status,
        worth_workshop::ERP_DRAFT
    );
    Ok(())
}
