//! The ERP's shipment events land on `MAIN` monotonically: an older event
//! arriving late is superseded, a repeated delivery deduplicated, and
//! neither changes once an operator undoes the newest admission on
//! `MAIN`, since the inbox and its cursor are not the order's history.
use worth::worker::{InboxKey, InboxStatus};
use worth_workshop::{SHIPMENT_CONFIRMED, SHIPMENT_DELIVERED, SHIPMENT_NONE, SHIPMENT_SHIPPED};

use super::desk_world::{Test, World, ORDER};

fn shipment(w: &World) -> Test<(u64, u64)> {
    let order = w.order(ORDER)?;
    Ok((
        order.shipment,
        w.shipments
            .sequence(&ORDER.to_be_bytes())?
            .unwrap_or_default(),
    ))
}

fn status(w: &World, key: InboxKey) -> Test<InboxStatus> {
    Ok(w.shipments.status(key)?)
}

#[test]
fn late_and_repeated_shipment_events_never_move_an_order_back() -> Test {
    let w = World::open()?;
    w.draft(ORDER)?;
    let (mut worker, _) = w.worker()?;
    let shipped = w.ship("evt-2", (ORDER, 2), SHIPMENT_SHIPPED)?;
    worker.drain_due()?;
    assert!(matches!(status(&w, shipped)?, InboxStatus::Admitted { .. }));
    assert_eq!(shipment(&w)?, (SHIPMENT_SHIPPED, 2));
    let late = w.ship("evt-1", (ORDER, 1), SHIPMENT_CONFIRMED)?;
    worker.drain_due()?;
    assert_eq!(status(&w, late)?, InboxStatus::Superseded { seen_seq: 2 });
    assert_eq!(shipment(&w)?, (SHIPMENT_SHIPPED, 2));
    assert_eq!(w.ship("evt-2", (ORDER, 2), SHIPMENT_SHIPPED)?, shipped);
    assert_eq!(status(&w, shipped)?, w.shipments.admit(shipped)?);
    Ok(())
}

#[test]
fn an_undo_on_main_neither_relands_a_delivery_nor_rewinds_its_cursor() -> Test {
    let w = World::open()?;
    w.draft(ORDER)?;
    let (mut worker, _) = w.worker()?;
    let shipped = w.ship("evt-2", (ORDER, 2), SHIPMENT_SHIPPED)?;
    worker.drain_due()?;
    assert_eq!(shipment(&w)?, (SHIPMENT_SHIPPED, 2));
    // The buyer can review the shipment. The connector can undo its
    // admission but has no grant to read the order.
    let seen = w.buyer_session()?.branch_head()?;
    let operator = w.session(w.sync.installed.principal())?;
    operator.history().undo(&seen)?;
    assert_eq!(shipment(&w)?, (SHIPMENT_NONE, 2), "the undo took it back");
    // The ERP retries the delivery: deduplicated, it lands nothing.
    let (headers, body) = {
        let event = worth_workshop::ShipmentEvent {
            number: ORDER,
            seq: 2,
            status: SHIPMENT_SHIPPED,
        };
        w.sync
            .connector
            .signed_event("evt-2", w.desk.home().clock()?, &event)?
    };
    assert_eq!(
        w.shipments.receive(&headers, &body)?.status,
        InboxStatus::Deduplicated
    );
    worker.drain_due()?;
    assert!(matches!(status(&w, shipped)?, InboxStatus::Admitted { .. }));
    assert_eq!(
        shipment(&w)?,
        (SHIPMENT_NONE, 2),
        "the retry landed nothing"
    );
    // The cursor survived the undo: an older event stays stale.
    let late = w.ship("evt-1", (ORDER, 1), SHIPMENT_CONFIRMED)?;
    worker.drain_due()?;
    assert_eq!(status(&w, late)?, InboxStatus::Superseded { seen_seq: 2 });
    assert_eq!(shipment(&w)?, (SHIPMENT_NONE, 2));
    // A newer event lands.
    let delivered = w.ship("evt-3", (ORDER, 3), SHIPMENT_DELIVERED)?;
    worker.drain_due()?;
    assert!(matches!(
        status(&w, delivered)?,
        InboxStatus::Admitted { .. }
    ));
    assert_eq!(shipment(&w)?, (SHIPMENT_DELIVERED, 3));
    Ok(())
}

#[test]
fn connector_and_job_admission_authenticate_with_public_webhook_signer() -> Test {
    let w = World::open()?;
    w.draft(ORDER)?;
    let (mut worker, _) = w.worker()?;
    let event = worth_workshop::ShipmentEvent {
        number: ORDER,
        seq: 1,
        status: SHIPMENT_CONFIRMED,
    };
    let body = worth::ops::encode_column(&event)?.into_vec();
    let headers = worth::worker::sign_webhook_request(
        w.sync.connector.key(),
        "evt-public-signer",
        w.desk.home().clock()?,
        &body,
    )?;
    let received = w.shipments.receive(&headers, &body)?;
    assert!(matches!(received.status, InboxStatus::Accepted));
    worker.drain_due()?;
    assert!(matches!(
        status(&w, received.key)?,
        InboxStatus::Admitted { .. }
    ));
    assert_eq!(shipment(&w)?, (SHIPMENT_CONFIRMED, 1));
    Ok(())
}
