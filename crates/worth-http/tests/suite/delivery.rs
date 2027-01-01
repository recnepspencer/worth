use super::bank::*;
use serde_json::{json, Value};
use std::time::Duration;
use worth_http::{BackpressurePolicy, HttpLimits, WorthBin, WorthFrame};
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget, Pace, Run, TickSpan, MAIN};

fn event(bytes: &[u8]) -> Test<WorthFrame> {
    let text = std::str::from_utf8(bytes)?;
    let (_, data) = text.split_once("data: ").ok_or("missing SSE data")?;
    Ok(serde_json::from_str(data.trim())?)
}

#[test]
fn shared_board_wakes_for_one_disclosed_field_and_transmits_only_its_patch() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let (socket, initial) = ws(&mut r)?;
    let (events, reset) = sse(&mut r)?;
    let region = r.connect(None)?;
    step(
        &mut r,
        region,
        &request("GET", "/regions", "Accept: text/event-stream\r\n", ""),
    )?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        1
    );
    let first = WorthBin::decode(payload(&initial)?)?;
    assert_eq!(first, event(&reset)?);
    let WorthFrame::Reset { page, cursor } = first else {
        return Err("expected Reset".into());
    };
    assert_eq!(page.pointer("/0/fields/balance"), Some(&json!(50)));
    let resumed = r.connect(None)?;
    step(&mut r, resumed, &upgrade())?;
    let resume = WorthFrame::Resume {
        path: "/board".into(),
        params: Value::Null,
        cursor: cursor.clone(),
    };
    let ack = step(&mut r, resumed, &binary(&resume)?)?;
    assert_eq!(
        WorthBin::decode(payload(&ack)?)?,
        WorthFrame::UpToDate { cursor }
    );
    let _pending = r.wait(Some(Duration::ZERO))?;
    w.home
        .session(w.teller)?
        .act(Run::fresh(SetNoteAndTax {
            account: w.account,
            note: 88,
            tax: 123,
        }))?
        .executed()?;
    assert!(!r.wait(Some(Duration::ZERO))?);
    for id in [socket, events, region] {
        assert!(step(&mut r, id, &[])?.is_empty());
    }
    w.balance(65)?;
    assert!(r.wait(Some(Duration::from_secs(2)))?);
    let delta = step(&mut r, socket, &[])?;
    assert_eq!(delta, step(&mut r, resumed, &[])?);
    let update = WorthBin::decode(payload(&delta)?)?;
    assert_eq!(update, event(&step(&mut r, events, &[])?)?);
    let WorthFrame::Delta { changes, .. } = update else {
        return Err("expected Delta".into());
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes.first().and_then(|v| v.pointer("/Update/patch")),
        Some(&json!({"balance":65}))
    );
    let WorthFrame::Delta { changes, .. } = event(&step(&mut r, region, &[])?)? else {
        return Err("no group update".into());
    };
    assert_eq!(
        changes,
        vec![json!({"Upsert":{"key":4,"sum":65,"count":1,"min":65,"max":65}})]
    );
    for id in [socket, events, resumed] {
        r.disconnect(id);
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        1
    );
    r.disconnect(region);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

fn transcript(hidden: bool) -> Test<Vec<Vec<u8>>> {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let (socket, initial) = ws(&mut r)?;
    let (events, reset) = sse(&mut r)?;
    let mut bytes = vec![initial, reset];
    if hidden {
        let teller = w.home.session(w.teller)?;
        create(&teller, HIDDEN, 777777)?;
        let branch = teller.branches().create("private")?;
        teller.branches().switch(branch)?;
        create(&teller, HIDDEN, 888888)?;
    }
    for id in [socket, events] {
        assert!(step(&mut r, id, &[])?.is_empty());
    }
    let id = r.connect(None)?;
    let get = request("GET", "/board", "", "");
    let response = step(&mut r, id, &get)?;
    assert!(response.starts_with(b"HTTP/1.1 200 "));
    assert!(std::str::from_utf8(&response)?.contains("ETag: "));
    bytes.push(response);
    let refusal = step(
        &mut r,
        id,
        &request("POST", "/refuse", "", r#"{"amount":0}"#),
    )?;
    let text = std::str::from_utf8(&refusal)?;
    assert!(
        text.contains("application/problem+json")
            && text.contains("NOT_AVAILABLE")
            && !text.contains("hidden")
    );
    bytes.push(refusal);
    w.balance(73)?;
    for id in [socket, events] {
        let changed = step(&mut r, id, &[])?;
        assert!(!changed.is_empty());
        bytes.push(changed);
    }
    Ok(bytes)
}

#[test]
fn hidden_rows_branches_and_commits_cannot_change_any_wire_bytes() -> Test {
    assert_eq!(transcript(false)?, transcript(true)?);
    Ok(())
}

#[test]
fn revoked_authority_discards_stalled_frames_even_during_debounce() -> Test {
    for scenario in ["stalled", "idle", "debounce", "expiry", "regrant"] {
        let pace = if scenario == "debounce" {
            Pace::debounce(TickSpan::new(5000).ok_or("span")?)
        } else {
            Pace::immediate()
        };
        let w = world(HttpLimits::default(), pace, || {})?;
        let g = worth_query_ops::OpsHome::new(&w.home).governance();
        let scope = GrantTarget::Scope(MAIN_SCOPE);
        if scenario == "expiry" {
            w.home.govern(|tx| {
                tx.grant(
                    &Grant::allow(
                        worth_query_host::grant_named(b"scope"),
                        w.clerk,
                        Rights::of(&[Ability::Read]),
                        scope,
                    )
                    .expiring_at(Timestamp::from_unix_micros(600)),
                )
            })?;
        }
        let mut r = w.server.reactor()?;
        let (socket, _) = ws(&mut r)?;
        let (events, _) = sse(&mut r)?;
        if matches!(scenario, "stalled" | "debounce" | "regrant") {
            w.balance(787878)?;
            for id in [socket, events] {
                let progress = r.step(id, &[], &mut Stalled)?;
                assert_eq!(progress.wants_write, scenario != "debounce");
            }
        }
        match scenario {
            "expiry" => {
                assert_eq!(r.next_timeout()?, Some(Duration::from_micros(500)));
                w.clock.advance(Duration::from_micros(500))?;
            }
            "regrant" => {
                let id = worth_query_host::grant_named(b"scope");
                w.home.govern(|tx| tx.revoke(scope, id))?;
                w.home.govern(|tx| {
                    tx.grant(&Grant::allow(
                        id,
                        w.clerk,
                        Rights::of(&[Ability::Read, Ability::Write]),
                        scope,
                    ))
                })?;
                w.balance(42)?;
            }
            "idle" => g.deactivate_principal(w.clerk)?,
            "debounce" => w
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Branch(MAIN),
                        worth_query_host::grant_named(b"enter"),
                    )
                })
                .map(|_| ())?,
            _ => w
                .home
                .govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"scope")))
                .map(|_| ())?,
        }
        let mut out = Vec::new();
        assert!(r.step(events, &[], &mut out)?.closed);
        assert_eq!(out, b"data: \"Revoked\"\n\n");
        out.clear();
        assert!(r.step(socket, &[], &mut out)?.closed);
        assert_eq!(out, [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3]);
        assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    }
    Ok(())
}

#[test]
fn five_hundred_stalled_mutations_collapse_to_one_current_reset_then_time_out() -> Test {
    let limits = HttpLimits {
        max_queued_frames: 1,
        max_queued_bytes: 1024,
        ..HttpLimits::default()
    };
    let w = world(limits, Pace::immediate(), || {})?;
    let mut r = w.server.reactor()?;
    let (id, _) = ws(&mut r)?;
    for n in 100..600 {
        w.balance(n)?;
        let progress = r.step(id, &[], &mut Stalled)?;
        assert!(progress.queued_bytes <= limits.max_queued_bytes);
        assert_eq!(progress.queued_frames, 1);
    }
    let frame = step(&mut r, id, &[])?;
    let WorthFrame::Reset { page, .. } = WorthBin::decode(payload(&frame)?)? else {
        return Err("no reset".into());
    };
    assert_eq!(page.pointer("/0/fields/balance"), Some(&json!(599)));
    w.balance(600)?;
    assert!(r.step(id, &[], &mut Stalled)?.wants_write);
    w.clock.advance(limits.write_timeout)?;
    assert!(r.step(id, &[], &mut Stalled)?.closed);
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn disconnect_policy_drops_the_slow_waiter_without_blocking_its_twin() -> Test {
    let limits = HttpLimits {
        max_queued_frames: 1,
        backpressure: BackpressurePolicy::DisconnectSlowConsumer,
        ..HttpLimits::default()
    };
    let w = world(limits, Pace::immediate(), || {})?;
    let mut r = w.server.reactor()?;
    let (slow, _) = ws(&mut r)?;
    let (fast, _) = ws(&mut r)?;
    for n in [222, 333] {
        w.balance(n)?;
        assert!(r.step(slow, &[], &mut Stalled)?.wants_write);
        assert!(!step(&mut r, fast, &[])?.is_empty());
    }
    assert_eq!(step(&mut r, slow, &[])?, [0x88, 2, 3, 245]);
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
        1
    );
    Ok(())
}
