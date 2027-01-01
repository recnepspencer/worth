//! The whole purchase over real loopback TCP, every connection TLS 1.3
//! on the X25519MLKEM768 hybrid: the buyer reads its order on its session
//! token, the ERP plugin proves its workload identity for a PQ-hybrid
//! token, reads the order its purpose discloses, completes its PQ-signed
//! lease at the completion route and relays a signed shipment event; the
//! pricing plugin relays a price change beyond tolerance to its own route.
use http::HeaderMap;
use worth_jobs::{JobCompletionReceipt, JobStatus, COMPLETE_PATH};
use worth_query_decl::Timestamp;
use worth_workshop::{
    access_token, ErpAck, ErpConnector, Error, PriceEvent, ShipmentEvent, SyncPurchaseOrderToErp,
    SyncRefused, BUYER_ORDERS_PATH, ERP_ORDERS_PATH, ERP_SUBMITTED, ERP_SYNCED, PRICES_PATH,
    SHIPMENTS_PATH, SHIPMENT_SHIPPED,
};

use super::buyer::Browser;
use super::desk_world::{Test, World, BOLTS, ORDER};
use super::wire::{request, Loopback, Reply};

/// A POST of `body` under `headers` as `door` carries it.
fn post(door: &impl Browser, path: &str, headers: &HeaderMap, body: &[u8]) -> Test<Reply> {
    let mut lines = String::from("Content-Type: application/octet-stream\r\n");
    for (name, value) in headers {
        lines.push_str(&format!("{name}: {}\r\n", value.to_str()?));
    }
    door.exchange(&request("POST", path, &lines, body))
}

#[test]
fn a_submitted_order_syncs_and_ships_over_post_quantum_loopback() -> Test {
    let w = World::open()?;
    let job = w.submit(ORDER)?;
    let session = w.buyer_session()?;
    let demand = worth_workshop::OrderPage {
        order: worth_workshop::PurchaseOrder::at(ORDER)?,
    };
    let world = session.at(session.pin()?.commit())?;
    let submitted = session.read(demand.clone())?;
    let mut follow = session.watch(demand.clone())?;
    assert_eq!(
        follow.frames()?.accept()?,
        worth_query_host::Live::Value(submitted.clone())
    );
    let (mut worker, leases) = w.worker()?;
    worker.drain_due()?;
    let lease = leases.try_recv()?;
    let now = w.desk.home().clock()?;
    let expires = Timestamp::from_unix_micros(now.unix_micros() + 60_000_000);
    Loopback::serve(&w.buyer_door, |idp| {
        Loopback::serve(&w.erp_door, |erp| {
            // The buyer's session token reads its order whole.
            let mine = idp.get(BUYER_ORDERS_PATH, &w.buyer.token)?;
            assert_eq!(mine.status, 200, "{}", mine.head);
            assert!(mine.text()?.contains("5000000"), "{}", mine.text()?);
            // Its token is no plugin's: the integration door refuses it.
            assert_eq!(erp.get(ERP_ORDERS_PATH, &w.buyer.token)?.status, 401);
            // The plugin proves its workload identity with its own key.
            let form = w.sync.connector.token_request([1; 16], expires)?;
            let issued = idp.form("/oauth/token", &form)?;
            let token = access_token(issued.text()?).ok_or("a workload token")?;
            // It reads the order its purpose discloses: never the budget.
            let synced = erp.get(ERP_ORDERS_PATH, token)?;
            assert_eq!(synced.status, 200, "{}", synced.head);
            assert!(synced.text()?.contains("Acme Fasteners"));
            assert!(!synced.text()?.contains("5000000"), "{}", synced.text()?);
            assert!(!synced.text()?.contains("walk away"));
            // It completes its PQ-signed lease at the completion route.
            let ack = ErpAck {
                number: ORDER,
                erp_order: 7001,
            };
            let body = ErpConnector::completion(&lease, &ack)?;
            let done = post(erp, COMPLETE_PATH, &HeaderMap::new(), &body)?;
            let receipt: JobCompletionReceipt = done.decode()?;
            assert!(!receipt.replayed);
            // And relays the ERP's shipment event, signed with its key.
            let event = ShipmentEvent {
                number: ORDER,
                seq: 1,
                status: SHIPMENT_SHIPPED,
            };
            let (headers, body) = w.sync.connector.signed_event("ship-1", now, &event)?;
            assert_eq!(post(erp, SHIPMENTS_PATH, &headers, &body)?.status, 200);
            // The pricing plugin relays a price move beyond tolerance.
            let quote = PriceEvent {
                number: ORDER,
                line: BOLTS.1,
                seq: 1,
                unit_price_cents: 140,
            };
            let relayed = w.price_change("price-1", &quote)?;
            let (headers, body) = relayed.ok_or("a move beyond tolerance")?;
            assert_eq!(post(erp, PRICES_PATH, &headers, &body)?.status, 200);
            Ok(())
        })
    })?;
    let synced = session.read(demand.clone())?;
    assert_eq!(synced.erp_order, 7001);
    assert_eq!(
        follow.frames()?.accept()?,
        worth_query_host::Live::Value(synced)
    );
    assert_eq!(world.read(demand)?, submitted);
    follow.close();
    w.pump(&mut worker, || {
        let intakes = w.desk.price_intakes()?.len();
        Ok(w.order(ORDER)?.shipment == SHIPMENT_SHIPPED && intakes == 1)
    })?;
    let order = w.order(ORDER)?;
    assert_eq!((order.erp_status, order.erp_order), (ERP_SYNCED, 7001));
    assert_eq!(
        order.total_cents,
        worth_query_host::Whole::Known(100 * 125 + 100 * 40),
        "the quote waits"
    );
    assert!(matches!(
        w.desk.jobs().status(&w.buyer_session()?, job)?,
        JobStatus::Completed { .. }
    ));
    Ok(())
}

#[test]
fn an_order_submits_once_and_one_never_drafted_not_at_all() -> Test {
    let w = World::open()?;
    let buyer = w.buyer_session()?;
    let unknown = worth_workshop::PurchaseDesk::submit(&buyer, 99, w.delegation);
    assert!(
        matches!(unknown, Err(Error::UnknownOrder(99))),
        "{unknown:?}"
    );
    w.submit(ORDER)?;
    let again = worth_workshop::PurchaseDesk::submit(&buyer, ORDER, w.delegation);
    assert!(
        matches!(&again, Err(Error::Jobs(e)) if matches!(**e, worth_jobs::Error::JobExists)),
        "{again:?}"
    );
    Ok(())
}

#[test]
fn an_acknowledgement_of_another_order_is_refused_and_the_buyer_told_why() -> Test {
    let w = World::open()?;
    let job = w.submit(ORDER)?;
    let (mut worker, leases) = w.worker()?;
    worker.drain_due()?;
    let lease = leases.try_recv()?;
    assert_eq!(w.complete(&lease, ORDER + 1, 7001)?.status, 422);
    let order = w.order(ORDER)?;
    assert_eq!((order.erp_status, order.erp_order), (ERP_SUBMITTED, 0));
    let told = (w.desk.jobs()).refusal::<SyncPurchaseOrderToErp>(&w.buyer_session()?, job)?;
    let expected = SyncRefused::AnotherOrder {
        asked: ORDER,
        acknowledged: ORDER + 1,
    };
    assert_eq!(told, Some(expected));
    assert_eq!(w.complete(&lease, ORDER, 7001)?.status, 409, "it ended");
    Ok(())
}
