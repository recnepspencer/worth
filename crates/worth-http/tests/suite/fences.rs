use super::bank::*;
use serde_json::json;
use std::io::{self, Write};
use worth_http::*;
use worth_query_host::Pace;

#[test]
fn the_same_projection_and_action_key_are_isolated_across_principals() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let mut other = w.server.reactor()?;
    let (clerk, first) = ws(&mut r)?;
    let (twin, second) = ws(&mut other)?;
    assert_eq!(first, second);
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        1
    );
    let staff = |input| -> Test<Vec<u8>> {
        Ok(String::from_utf8(input)?
            .replace("Bearer verified", "Bearer staff")
            .into_bytes())
    };
    let third = other.connect(None)?;
    step(&mut other, third, &staff(upgrade())?)?;
    let response = step(&mut other, third, &binary(&subscribe())?)?;
    let WorthFrame::Reset { page, .. } = WorthBin::decode(payload(&response)?)? else {
        return Err("missing staff reset".into());
    };
    assert_eq!(page.pointer("/0/fields/tax"), Some(&json!(42)));
    assert_ne!(first, response);
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        2
    );
    let post = request(
        "POST",
        "/deposit",
        "Idempotency-Key: overlap\r\n",
        r#"{"amount":1}"#,
    );
    for bytes in [post.clone(), staff(post)?] {
        let id = r.connect(None)?;
        let response = String::from_utf8(step(&mut r, id, &bytes)?)?;
        assert!(response.contains("Executed"));
    }
    for reactor in [&mut r, &mut other] {
        assert!(reactor.wait(Some(std::time::Duration::ZERO))?);
    }
    let change = step(&mut other, twin, &[])?;
    assert!(!change.is_empty());
    assert_eq!(change, step(&mut r, clerk, &[])?);
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.clerk)?;
    for (reactor, socket) in [(&mut r, clerk), (&mut other, twin)] {
        assert!(reactor.wait(Some(std::time::Duration::ZERO))?);
        let mut out = Vec::new();
        assert!(reactor.step(socket, &[], &mut out)?.closed);
        assert_eq!(out, [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3]);
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        1
    );
    other.disconnect(third);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn a_connection_slot_is_generation_scoped_and_body_admission_is_bounded() -> Test {
    let limits = HttpLimits {
        max_connections: 2,
        max_concurrent_requests: 1,
        max_headers: 3,
        ..HttpLimits::default()
    };
    let w = world(limits, Pace::immediate(), || {})?;
    let mut r = w.server.reactor()?;
    let first = r.connect(None)?;
    let second = r.connect(None)?;
    assert!(matches!(r.connect(None), Err(Error::Busy)));
    let head = format!("POST /deposit HTTP/1.1\r\nHost: bank\r\n{AUTH}Content-Length: 3\r\n\r\n");
    assert!(step(&mut r, first, head.as_bytes())?.is_empty());
    let mut out = Vec::new();
    let p = r.step(second, format!("{head}5").as_bytes(), &mut out)?;
    assert!(p.closed && out.starts_with(b"HTTP/1.1 503 "));
    assert_eq!(p.consumed, head.len());
    let replacement = r.connect(None)?;
    assert!(matches!(r.step(second, &[], &mut out), Err(Error::Missing)));
    r.disconnect(second);
    let extra = request("POST", "/deposit", "X-Extra: 1\r\n", "3");
    let mut out = Vec::new();
    let p = r.step(replacement, &extra, &mut out)?;
    assert!(p.closed && out.starts_with(b"HTTP/1.1 431 "));
    assert_eq!(p.consumed + 1, extra.len());
    assert!(step(&mut r, first, b"1")?.is_empty());
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.clerk)?;
    let mut refused = Vec::new();
    let p = r.step(first, b"5", &mut refused)?;
    assert_eq!(p.consumed, 0);
    assert!(p.closed && refused.starts_with(b"HTTP/1.1 401 "));
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn socket_actions_share_the_rest_replay_fence_and_require_the_disclosed_head() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let (id, reset) = ws(&mut r)?;
    let WorthFrame::Reset { cursor, .. } = WorthBin::decode(payload(&reset)?)? else {
        return Err("missing reset".into());
    };
    assert!(step(&mut r, id, &binary(&WorthFrame::Unsubscribe)?)?.is_empty());
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    let action = |key: &str| {
        binary(&WorthFrame::Action {
            path: "/deposit".into(),
            input: json!({"amount":4}),
            key: key.into(),
            expected: Some(ExpectedHead::new(cursor.clone())),
        })
    };
    let reply = step(&mut r, id, &action("credit")?)?;
    assert_eq!(
        WorthBin::decode(payload(&reply)?)?,
        WorthFrame::Answer(json!({"outcome":"Executed","result":null}))
    );
    let http = r.connect(None)?;
    let headers = format!("If-Match: \"{cursor}\"\r\nIdempotency-Key: credit\r\n");
    let replay = String::from_utf8(step(
        &mut r,
        http,
        &request("POST", "/deposit", &headers, r#"{"amount":4}"#),
    )?)?;
    assert!(replay.ends_with(r#"{"outcome":"Executed","result":null}"#));
    let stale = step(&mut r, id, &action("fresh")?)?;
    let WorthFrame::Answer(problem) = WorthBin::decode(payload(&stale)?)? else {
        return Err("missing problem".into());
    };
    assert_eq!(problem.get("status"), Some(&json!(412)));
    Ok(())
}

#[test]
fn one_frame_sse_budget_preserves_the_http_preamble_when_the_first_reset_is_revoked() -> Test {
    let limits = HttpLimits {
        max_queued_frames: 1,
        ..HttpLimits::default()
    };
    let w = world(limits, Pace::immediate(), || {})?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let get = request("GET", "/board", "Accept: text/event-stream\r\n", "");
    let p = r.step(id, &get, &mut Stalled)?;
    assert!(p.wants_write && p.queued_frames == 1);
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.clerk)?;
    let mut response = Vec::new();
    assert!(r.step(id, &[], &mut response)?.closed);
    let text = String::from_utf8(response)?;
    assert!(text.starts_with("HTTP/1.1 200 OK"));
    assert_eq!(
        text.split_once("\r\n\r\n").map(|(_, body)| body),
        Some("data: \"Revoked\"\n\n")
    );
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

struct RevokeAfterByte<'a>(&'a World, usize);
impl Write for RevokeAfterByte<'_> {
    fn write(&mut self, outgoing: &[u8]) -> io::Result<usize> {
        assert!(!outgoing.is_empty());
        assert_eq!(self.1, 0, "continued a revoked frame");
        worth_query_ops::OpsHome::new(&self.0.home)
            .governance()
            .deactivate_principal(self.0.clerk)
            .map_err(io::Error::other)?;
        self.1 += 1;
        Ok(1)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn revocation_during_a_short_write_aborts_without_finishing_the_frame() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let (id, _) = ws(&mut r)?;
    w.balance(51)?;
    let mut writer = RevokeAfterByte(&w, 0);
    assert!(r.step(id, &[], &mut writer)?.closed);
    assert_eq!(writer.1, 1);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn a_draining_answer_rechecks_standing_between_short_writes_without_a_subscription() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    step(&mut r, id, &upgrade())?;
    let action = binary(&WorthFrame::Action {
        path: "/deposit".into(),
        input: json!({"amount":1}),
        key: "drain".into(),
        expected: None,
    })?;
    assert!(r.step(id, &action, &mut Stalled)?.wants_write);
    w.server.begin_drain();
    let mut writer = RevokeAfterByte(&w, 0);
    assert!(r.step(id, &[], &mut writer)?.closed);
    assert_eq!(writer.1, 1);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}
