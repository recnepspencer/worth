//! The whole purchase over real loopback TCP, every connection TLS 1.3
//! on the X25519MLKEM768 hybrid: the buyer reads its order on its session
//! token, the ERP plugin proves its workload identity for a PQ-hybrid
//! token, reads the order its purpose discloses, completes its PQ-signed
//! lease at the completion route and relays a signed shipment event.
use http::HeaderMap;
use worth_jobs::{JobCompletionReceipt, JobStatus, COMPLETE_PATH};
use worth_query_host::Timestamp;
use worth_workshop::{
    access_token, ErpAck, ErpConnector, ShipmentEvent, BUYER_ORDERS_PATH, ERP_ORDERS_PATH,
    ERP_SYNCED, SHIPMENTS_PATH, SHIPMENT_SHIPPED,
};

use super::buyer::Browser;
use super::desk_world::{Test, World, ORDER};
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
            Ok(())
        })
    })?;
    w.pump(&mut worker, || {
        Ok(w.order(ORDER)?.shipment == SHIPMENT_SHIPPED)
    })?;
    let order = w.order(ORDER)?;
    assert_eq!((order.erp_status, order.erp_order), (ERP_SYNCED, 7001));
    assert_eq!(order.total_cents, 100 * 125 + 100 * 40);
    assert!(matches!(
        w.desk.jobs().status(job)?,
        JobStatus::Completed { .. }
    ));
    Ok(())
}
