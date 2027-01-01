//! A sync attempt whose holder stalls past its lease is reissued, and the
//! stalled holder's late completion is refused at the completion route:
//! the order lands the live attempt's acknowledgement once, a repeat of
//! it is answered as a replay, and nothing lands twice.
use std::time::Duration;

use worth::worker::{JobCompletionReceipt, JobStatus};
use worth_workshop::{ERP_SYNCED, SYNC_LEASE};

use super::desk_world::{Test, World, ORDER};

#[test]
fn a_zombie_lease_is_refused_and_the_live_one_lands_once() -> Test {
    let w = World::open()?;
    let job = w.submit(ORDER)?;
    let (mut worker, leases) = w.worker()?;
    worker.drain_due()?;
    let zombie = leases.try_recv()?;
    // The holder stalls; once its lease lapses the ledger reissues it.
    w.advance(SYNC_LEASE + Duration::from_secs(1))?;
    let mut live = None;
    for _ in 0..16 {
        worker.wake();
        worker.drain_due()?;
        live = leases.try_recv().ok();
        if live.is_some() {
            break;
        }
        w.advance(Duration::from_secs(1))?;
    }
    let live = live.ok_or("the attempt was reissued")?;
    assert_eq!(
        w.complete(&zombie, ORDER, 111)?.status,
        409,
        "the zombie is refused"
    );
    assert_eq!(w.order(ORDER)?.erp_order, 0, "and landed nothing");
    let landed: JobCompletionReceipt = w.complete(&live, ORDER, 222)?.decode()?;
    assert!(!landed.replayed);
    let replay: JobCompletionReceipt = w.complete(&live, ORDER, 222)?.decode()?;
    assert!(replay.replayed, "a repeat lands nothing new");
    assert_eq!((replay.job, replay.attempt), (landed.job, landed.attempt));
    assert_eq!(
        w.complete(&zombie, ORDER, 111)?.status,
        409,
        "even after it landed"
    );
    let order = w.order(ORDER)?;
    assert_eq!((order.erp_status, order.erp_order), (ERP_SYNCED, 222));
    let attempt = landed.attempt;
    assert!(
        matches!(w.desk.jobs().status(&w.buyer_session()?, job)?, JobStatus::Completed { attempt: a } if a == attempt)
    );
    Ok(())
}
