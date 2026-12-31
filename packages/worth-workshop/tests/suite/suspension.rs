//! Suspending the sync plugin ends every door it held at once: its
//! workload token, a session it had open, a lease it was handed, a
//! delivery accepted but not yet admitted, new tokens and new dispatches.
//! The pricing plugin and the buyer work on untouched.
use worth_jobs::{InboxStatus, JobStatus, PluginHost, RejectReason};
use worth_query_host::Run;
use worth_workshop::{
    order_ref, PurchaseOrder, ShipmentUpdate, ERP_ORDERS_PATH, SHIPMENT_CONFIRMED,
};

use super::buyer::Browser;
use super::desk_world::{Test, World, BOLTS, ORDER};

#[test]
fn a_suspended_plugin_loses_its_token_session_lease_webhooks_and_dispatch() -> Test {
    let w = World::open()?;
    let (mut worker, leases) = w.worker()?;
    w.submit(ORDER)?;
    worker.drain_due()?;
    let lease = leases.try_recv()?;
    let token = w.token(&w.sync, 1)?;
    assert_eq!(w.erp_door.get(ERP_ORDERS_PATH, &token)?.status, 200);
    let home = w.desk.home();
    let id = w.sync.installed.plugin_id();
    let session = PluginHost::open_session(home, id)?;
    let pending = w.ship("ship-1", (ORDER, 1), SHIPMENT_CONFIRMED)?;
    PluginHost::suspend(home, w.desk.sso().identity(), id)?;
    assert_eq!(w.erp_door.get(ERP_ORDERS_PATH, &token)?.status, 401);
    let around = session.act(
        Run::fresh(session.principal(), ShipmentUpdate {}),
        |d, _| {
            Ok(d.set(
                order_ref(ORDER),
                PurchaseOrder::SHIPMENT,
                SHIPMENT_CONFIRMED,
            )?)
        },
    );
    assert!(around.is_err(), "its open session is closed");
    assert_eq!(w.complete(&lease, ORDER, 7001)?.status, 409);
    w.pump(&mut worker, || {
        Ok(!matches!(
            w.shipments.status(pending)?,
            InboxStatus::Accepted
        ))
    })?;
    assert_eq!(
        w.shipments.status(pending)?,
        InboxStatus::Rejected {
            reason: RejectReason::Authority
        }
    );
    let next = w.submit(ORDER + 1)?;
    worker.drain_due()?;
    assert!(
        leases.try_recv().is_err(),
        "nothing more is dispatched to it"
    );
    assert!(matches!(
        w.desk.jobs().status(&w.buyer_session()?, next)?,
        JobStatus::RefusedAuthority { .. }
    ));
    assert!(w.token(&w.sync, 2).is_err(), "it is issued no new token");
    let order = w.order(ORDER)?;
    assert_eq!((order.erp_order, order.shipment), (0, 0));
    // The pricing plugin still relays, and the buyer still drafts.
    let repriced = w.reprice("price-1", BOLTS, 1, 140)?;
    w.pump(&mut worker, || {
        Ok(matches!(
            w.prices.status(repriced)?,
            InboxStatus::Quarantined { .. }
        ))
    })?;
    w.draft(ORDER + 2)?;
    assert_eq!(w.order(ORDER + 2)?.lines.len(), 2);
    Ok(())
}
