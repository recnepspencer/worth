use super::bank::*;
use std::{sync::Arc, time::Duration};
use worth_http::{Error, HttpLimits};
use worth_query_host::{Pace, PrincipalStatus};

#[test]
fn refused_heads_consume_no_body_or_pipelined_bytes() -> Test {
    let world = world(
        HttpLimits {
            max_body_bytes: 16,
            ..HttpLimits::default()
        },
        Pace::immediate(),
        || {},
    )?;
    let mut r = world.server.reactor()?;
    for (auth, fields, status) in [
        ("", "Content-Length: 6", 401),
        ("Authorization: bad\r\n", "Content-Length: 6", 401),
        (
            "Authorization: Bearer unknown\r\n",
            "Content-Length: 6",
            401,
        ),
        (AUTH, "Transfer-Encoding: chunked\r\nContent-Length: 6", 400),
        (AUTH, "Content-Length: 6\r\ncontent-length: 6", 400),
        (AUTH, "Content-Length: +6", 400),
        (AUTH, "Transfer-Encoding: gzip, chunked", 400),
        (AUTH, "Expect: 100-continue\r\nContent-Length: 6", 400),
        (AUTH, "Content-Length: 17", 413),
        (AUTH, "Content-Length: 6", 401),
    ] {
        if auth == AUTH && status == 401 {
            worth_query_ops::OpsHome::new(&world.home)
                .governance()
                .deactivate_principal(world.clerk)?;
        }
        let id = r.connect(None)?;
        let head = format!("POST /deposit HTTP/1.1\r\nHost: bank\r\n{auth}{fields}\r\n\r\n");
        let mut out = Vec::new();
        let p = r.step(
            id,
            format!("{head}SECRETGET /board HTTP/1.1\r\n").as_bytes(),
            &mut out,
        )?;
        assert_eq!(p.consumed, head.len());
        assert!(p.closed);
        assert!(out.starts_with(format!("HTTP/1.1 {status} ").as_bytes()));
        assert_eq!(
            worth_query_ops::OpsHome::new(&world.home).census()?.total(),
            0
        );
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&world.home)
            .governance()
            .find_principal(b"ghost")?
            .1,
        PrincipalStatus::Unknown
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&world.home)
            .governance()
            .find_principal(b"clerk")?
            .1,
        PrincipalStatus::Suspended
    );
    Ok(())
}

#[test]
fn keyed_deposits_report_replay_and_bind_request_and_disclosed_validator() -> Test {
    let world = open()?;
    let mut r = world.server.reactor()?;
    let id = r.connect(None)?;
    let get = request("GET", "/board", "", "");
    let before = String::from_utf8(step(&mut r, id, &get)?)?;
    assert!(before.contains("\"balance\":50"));
    let tag = before
        .lines()
        .find_map(|s| s.strip_prefix("ETag: "))
        .ok_or("no validator")?;
    let post = |key: &str, n: &str| {
        request(
            "POST",
            "/deposit",
            &format!("Idempotency-Key: {key}\r\nIf-Match: {tag}\r\n"),
            &format!(r#"{{"amount":{n}}}"#),
        )
    };
    let reply = String::from_utf8(step(&mut r, id, &post("a", "5"))?)?;
    assert!(
        reply.ends_with(r#"{"outcome":"Executed","result":null}"#),
        "{reply}"
    );
    let replay = String::from_utf8(step(&mut r, id, &post("a", "5"))?)?;
    assert_eq!(replay, reply);
    let conflict = String::from_utf8(step(&mut r, id, &post("a", "6"))?)?;
    assert!(conflict.starts_with("HTTP/1.1 409 ") && conflict.contains("KEY_CONFLICT"));
    let id = r.connect(None)?;
    assert!(step(&mut r, id, &post("b", "5"))?.starts_with(b"HTTP/1.1 412 "));
    let id = r.connect(None)?;
    let after = String::from_utf8(step(&mut r, id, &get)?)?;
    assert!(!after.contains(tag) && after.contains("\"balance\":55"));
    let alternate = request(
        "POST",
        "/credit",
        &format!("Idempotency-Key: a\r\nIf-Match: {tag}\r\n"),
        r#"{"amount":5}"#,
    );
    let conflict = String::from_utf8(step(&mut r, id, &alternate)?)?;
    assert!(
        conflict.starts_with("HTTP/1.1 409 ") && conflict.contains("KEY_CONFLICT"),
        "{conflict}"
    );
    let id = r.connect(None)?;
    let current = after
        .lines()
        .find_map(|line| line.strip_prefix("ETag: "))
        .ok_or("no new validator")?;
    let changed = request(
        "POST",
        "/deposit",
        &format!("Idempotency-Key: a\r\nIf-Match: {current}\r\n"),
        r#"{"amount":5}"#,
    );
    let conflict = String::from_utf8(step(&mut r, id, &changed)?)?;
    assert!(
        conflict.starts_with("HTTP/1.1 409 ") && conflict.contains("KEY_CONFLICT"),
        "{conflict}"
    );
    Ok(())
}

#[test]
fn chunk_boundaries_and_keep_alive_do_not_splice_requests() -> Test {
    let world = open()?;
    let mut r = world.server.reactor()?;
    let id = r.connect(None)?;
    let head =
        format!("POST /deposit HTTP/1.1\r\nHost: bank\r\n{AUTH}Transfer-Encoding: chunked\r\n\r\n");
    let mut out = Vec::new();
    for b in format!("{head}b\r\n{{\"amount\":1\r\n2\r\n5}}\r\n0\r\n\r\n").bytes() {
        out.extend(step(&mut r, id, &[b])?);
    }
    assert!(String::from_utf8(out)?.contains("\"result\":null"));
    let got = step(&mut r, id, &request("GET", "/board", "", ""))?;
    assert!(String::from_utf8(got)?.contains("\"balance\":65"));
    let mut out = Vec::new();
    let oversized = format!("{head}100001\r\n");
    let p = r.step(id, format!("{oversized}x").as_bytes(), &mut out)?;
    assert!(p.closed && out.starts_with(b"HTTP/1.1 413 "));
    assert_eq!(p.consumed, oversized.len());
    Ok(())
}

#[test]
fn in_flight_retries_and_shutdown_never_fence_the_admitted_writer() -> Test {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::sync_channel(1);
    let (release, wait) = mpsc::sync_channel(1);
    let wait = Arc::new(std::sync::Mutex::new(wait));
    let world = world(HttpLimits::default(), Pace::immediate(), move || {
        assert!(tx.send(()).is_ok());
        assert!(wait
            .lock()
            .is_ok_and(|rx| rx.recv_timeout(Duration::from_secs(15)).is_ok()));
    })?;
    let post = request(
        "POST",
        "/deposit",
        "Idempotency-Key: shared\r\n",
        r#"{"amount":3}"#,
    );
    std::thread::scope(|scope| -> Test {
        let worker = scope.spawn(|| -> Result<Vec<u8>, Error> {
            let mut r = world.server.reactor()?;
            let id = r.connect(None)?;
            let mut out = Vec::new();
            r.step(id, &post, &mut out)?;
            Ok(out)
        });
        rx.recv_timeout(Duration::from_secs(10))?;
        let mut r = world.server.reactor()?;
        let id = r.connect(None)?;
        let busy = String::from_utf8(step(&mut r, id, &post)?)?;
        assert!(
            busy.starts_with("HTTP/1.1 409 ")
                && busy.contains("IN_FLIGHT")
                && busy.contains("\"retryable\":true")
        );
        assert!(matches!(
            world.server.shutdown(Duration::ZERO),
            Err(Error::Deadline)
        ));
        assert!(matches!(r.connect(None), Err(Error::Draining)));
        release.send(())?;
        let reply = String::from_utf8(worker.join().map_err(|_| "worker failed")??)?;
        assert!(reply.contains("Connection: close") && reply.contains("\"result\":null"));
        Ok(())
    })?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&world.home).census()?.total(),
        0
    );
    world.server.shutdown(Duration::ZERO)?;
    Ok(())
}

#[test]
fn a_refused_deposit_returns_only_the_declared_rule_tag() -> Test {
    let world = open()?;
    let mut reactor = world.server.reactor()?;
    let id = reactor.connect(None)?;
    let action = request(
        "POST",
        "/deposit",
        "Idempotency-Key: overdraft-check\r\n",
        r#"{"amount":-51}"#,
    );
    let response = String::from_utf8(step(&mut reactor, id, &action)?)?;
    assert!(response.starts_with("HTTP/1.1 409 "), "{response}");
    let (_, body) = response.split_once("\r\n\r\n").ok_or("missing body")?;
    let problem: serde_json::Value = serde_json::from_str(body)?;
    assert_eq!(
        problem.get("code"),
        Some(&serde_json::json!("REL_GATE_REFUSED"))
    );
    assert_eq!(
        problem.get("gate_reason"),
        Some(&serde_json::json!("overdraft"))
    );
    assert!(!body.contains("private gate detail"));
    Ok(())
}

#[test]
fn signed_pages_return_each_of_250_accounts_once() -> Test {
    let world = open()?;
    let teller = world.home.session(world.teller)?;
    teller.act(BulkAccounts {
        start: 51,
        end: 300,
    })?;
    let mut reactor = world.server.reactor()?;
    let mut get = |path: &str| -> Test<String> {
        let id = reactor.connect(None)?;
        Ok(String::from_utf8(step(
            &mut reactor,
            id,
            &request("GET", path, "Connection: close\r\n", ""),
        )?)?)
    };
    let mut path = "/board?limit=17".to_owned();
    let mut balances = Vec::new();
    for expected in (0..250).step_by(17) {
        let reply = get(&path)?;
        assert!(reply.starts_with("HTTP/1.1 200 "), "{reply}");
        let page: serde_json::Value =
            serde_json::from_str(reply.split_once("\r\n\r\n").ok_or("missing body")?.1)?;
        let rows = page
            .get("rows")
            .and_then(serde_json::Value::as_array)
            .ok_or("missing rows")?;
        assert_eq!(rows.len(), 17.min(250 - expected));
        for row in rows {
            balances.push(
                row.pointer("/fields/balance")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or("missing balance")?,
            );
        }
        if balances.len() == 250 {
            assert_eq!(page.get("next_cursor"), Some(&serde_json::Value::Null));
        } else {
            let cursor = page
                .get("next_cursor")
                .and_then(serde_json::Value::as_str)
                .ok_or("missing continuation")?;
            if expected == 0 {
                let resumed = get(&format!("/board?cursor={cursor}"))?;
                let default_page: serde_json::Value =
                    serde_json::from_str(resumed.split_once("\r\n\r\n").ok_or("missing body")?.1)?;
                assert_eq!(
                    default_page
                        .get("rows")
                        .and_then(serde_json::Value::as_array)
                        .map(Vec::len),
                    Some(20)
                );
                assert!(get(&format!("/board?cursor={cursor}AAAA"))?.starts_with("HTTP/1.1 400 "));
            }
            path = format!("/board?cursor={cursor}&limit=17");
        }
    }
    balances.sort_unstable();
    assert_eq!(balances, (50..300).collect::<Vec<_>>());
    for invalid in ["cursor=!", "limit=0", "limit=17&limit=1", "limit=999999"] {
        assert!(get(&format!("/board?{invalid}"))?.starts_with("HTTP/1.1 400 "));
    }
    Ok(())
}

#[test]
fn identical_page_rows_with_a_new_continuation_have_distinct_validators() -> Test {
    let world = open()?;
    let mut reactor = world.server.reactor()?;
    let mut get = || -> Test<(String, serde_json::Value)> {
        let id = reactor.connect(None)?;
        let reply = String::from_utf8(step(
            &mut reactor,
            id,
            &request("GET", "/board?limit=1", "", ""),
        )?)?;
        let tag = reply
            .lines()
            .find_map(|s| s.strip_prefix("ETag: "))
            .ok_or("missing ETag")?;
        Ok((
            tag.to_owned(),
            serde_json::from_str(reply.split_once("\r\n\r\n").ok_or("missing page")?.1)?,
        ))
    };
    let (first, before) = get()?;
    world
        .home
        .session(world.teller)?
        .act(BulkAccounts { start: 50, end: 51 })?;
    let (second, after) = get()?;
    assert_eq!(
        before.get("rows").ok_or("missing rows")?,
        after.get("rows").ok_or("missing rows")?
    );
    assert_ne!(
        before.get("next_cursor").ok_or("missing cursor")?,
        after.get("next_cursor").ok_or("missing cursor")?
    );
    assert_ne!(first, second);
    Ok(())
}

#[test]
fn a_window_validator_survives_hidden_writes_but_cannot_cross_audiences_or_windows() -> Test {
    let w = open()?;
    let staff = w.home.session(w.teller)?;
    create(&staff, MAIN_SCOPE, 60)?;
    let send = |method, path, credential: &str, headers: &str, body: &str| -> Test<String> {
        let mut r = w.server.reactor()?;
        let id = r.connect(None)?;
        let bytes = String::from_utf8(request(method, path, headers, body))?
            .replace("Bearer verified", &format!("Bearer {credential}"));
        Ok(String::from_utf8(step(&mut r, id, bytes.as_bytes())?)?)
    };
    let window = "/board?limit=1";
    let before = send("GET", window, "verified", "", "")?;
    let tag = before
        .lines()
        .find_map(|s| s.strip_prefix("ETag: "))
        .ok_or("window validator")?;
    assert!(before.contains(r#""next_cursor":""#));
    create(&staff, HIDDEN, 444)?;
    assert_eq!(before, send("GET", window, "verified", "", "")?);
    let header = format!("If-Match: {tag}\r\n");
    assert!(send("GET", "/board", "verified", &header, "")?.starts_with("HTTP/1.1 412 "));
    for credential in ["staff", "auditing"] {
        assert!(
            send("POST", "/deposit", credential, &header, r#"{"amount":1}"#)?
                .starts_with("HTTP/1.1 412 ")
        );
    }
    let credited = send("POST", "/deposit", "verified", &header, r#"{"amount":1}"#)?;
    assert!(
        credited.ends_with(r#"{"outcome":"Executed","result":null}"#),
        "{credited}"
    );
    Ok(())
}

fn lost_deposit(headers: &str) -> Test {
    let (media, arm) = super::wal_reply::on(&worth_store::RamDisk::new());
    let w = world_on(media, HttpLimits::default(), Pace::immediate(), || {})?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    arm(1);
    super::wal_reply::check(&step(
        &mut r,
        id,
        &request("POST", "/deposit", headers, r#"{"amount":4}"#),
    )?)
}
#[test]
fn fresh_deposit_losing_wal_reply_is_indeterminate() -> Test {
    lost_deposit("")
}
#[test]
fn keyed_deposit_losing_wal_reply_is_indeterminate() -> Test {
    lost_deposit("Idempotency-Key: lost\r\n")
}
