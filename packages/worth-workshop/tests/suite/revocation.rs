//! A delegated sync lands on the buyer's authority as it stands when the
//! result lands, not when the job was submitted: a buyer deactivated, or
//! a delegation revoked, mid-job leaves the plugin's write-back refused
//! and the order as it was.
use worth_jobs::{JobAuthority, JobStatus};
use worth_workshop::{ERP_SUBMITTED, ERP_SYNCED};

use super::desk_world::{Test, World, ORDER};

/// The order as the lead reads it, after the buyer may have left.
fn as_lead(w: &World) -> Test<(u64, u64)> {
    let order = w
        .desk
        .order(&w.session(w.lead)?, ORDER)?
        .ok_or("the lead sees the order")?;
    assert_eq!(order.budget_cents, None, "the lead never reads the budget");
    Ok((order.erp_status, order.erp_order))
}

#[test]
fn a_buyer_deactivated_mid_job_refuses_its_delegated_write_back() -> Test {
    let w = World::open()?;
    let job = w.submit(ORDER)?;
    let (mut worker, leases) = w.worker()?;
    worker.drain_due()?;
    let lease = leases.try_recv()?;
    worth_query_ops::OpsHome::new(w.desk.home())
        .governance()
        .deactivate_principal(w.buyer.principal)?;
    assert_eq!(w.complete(&lease, ORDER, 7001)?.status, 409);
    assert!(matches!(
        w.desk.jobs().status(&w.buyer_session()?, job),
        Err(worth_jobs::Error::UnknownJob)
    ));
    assert_eq!(as_lead(&w)?, (ERP_SUBMITTED, 0));
    Ok(())
}

#[test]
fn a_delegation_lands_while_it_stands_and_is_refused_once_revoked() -> Test {
    let w = World::open()?;
    let (mut worker, leases) = w.worker()?;
    w.submit(ORDER)?;
    worker.drain_due()?;
    assert_eq!(w.complete(&leases.try_recv()?, ORDER, 7001)?.status, 200);
    assert_eq!(as_lead(&w)?, (ERP_SYNCED, 7001));
    let next = w.submit(ORDER + 1)?;
    worker.drain_due()?;
    let lease = leases.try_recv()?;
    let JobAuthority::Delegated { grant, target, .. } = w.delegation else {
        return Err("a delegation".into());
    };
    w.desk.home().govern(|tx| tx.revoke(target, grant))?;
    assert_eq!(w.complete(&lease, ORDER + 1, 7002)?.status, 409);
    assert!(matches!(
        w.desk.jobs().status(&w.buyer_session()?, next)?,
        JobStatus::RefusedAuthority { .. }
    ));
    let order = w.order(ORDER + 1)?;
    assert_eq!((order.erp_status, order.erp_order), (ERP_SUBMITTED, 0));
    Ok(())
}
