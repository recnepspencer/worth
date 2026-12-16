//! `POST /webhooks/<provider>`: the route reads at most the provider's
//! body limit, answers `200 OK` for a delivery appended or already held,
//! and names why any other was refused.
use http::HeaderMap;
use worth_http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth_jobs::Error;

use super::http::{exchange, Nobody};
use super::webhook_world::{paid, signed, Shop, Test, World, SECRET};

const PATH: &str = "/webhooks/billing";

fn post(server: &WorthHttpServer<Shop>, headers: &HeaderMap, body: &[u8]) -> Test<u16> {
    let mut request = format!("POST {PATH} HTTP/1.1\r\nHost: shop.example.com\r\n").into_bytes();
    for (name, value) in headers {
        request.extend_from_slice(format!("{name}: {}\r\n", value.to_str()?).as_bytes());
    }
    request.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    request.extend_from_slice(body);
    Ok(exchange(server, &request)?.0)
}

#[test]
fn the_route_answers_each_delivery_and_refuses_one_byte_over_the_limit() -> Test {
    let w = World::new()?;
    let mut config = worth_jobs::WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    let body = paid(1, 1)?;
    config.max_body_bytes = body.len();
    let mount = w.ingress.mount::<super::webhook_world::Billing, _>(
        config,
        worth_jobs::WebhookAdmission::new(super::webhook_world::record),
    )?;
    let mut routes = WorthHttpRouter::<Shop>::new();
    assert!(matches!(
        mount.route(&mut routes, "/webhooks/other"),
        Err(Error::InvalidConfig)
    ));
    mount.route(&mut routes, PATH)?;
    let server = WorthHttpServer::new(w.home.clone(), routes, Nobody, HttpLimits::default())?;
    let now = w.seconds()?;
    let sent = signed(SECRET, "evt_1", now, &body)?;
    assert_eq!(post(&server, &sent, &body)?, 200);
    assert_eq!(
        post(&server, &sent, &body)?,
        200,
        "a repeat is answered alike"
    );
    let mut forged = body.clone();
    *forged.last_mut().ok_or("a body")? ^= 1;
    assert_eq!(post(&server, &sent, &forged)?, 401);
    let stale = signed(SECRET, "evt_2", now - 301, &body)?;
    assert_eq!(post(&server, &stale, &body)?, 400);
    let over = [body.clone(), vec![0]].concat();
    let big = signed(SECRET, "evt_3", now, &over)?;
    assert_eq!(post(&server, &big, &over)?, 413);
    w.worker(&mount)?.drain_due()?;
    assert_eq!(w.payments()?, [(1, 1)]);
    Ok(())
}
