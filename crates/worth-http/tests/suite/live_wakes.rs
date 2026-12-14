//! Wakes and revisions that a peer or reactor has fallen behind on.
use super::bank::*;
use serde_json::json;
use std::time::Duration;
use worth_http::{ConnectionId, Error, Reactor, WorthBin, WorthFrame};

const SOON: Option<Duration> = Some(Duration::from_secs(2));

fn frame(r: &mut Reactor<'_, Bank>, id: ConnectionId) -> Test<WorthFrame> {
    Ok(WorthBin::decode(payload(&step(r, id, &[])?)?)?)
}

#[test]
fn a_subscriber_that_missed_revisions_resets_while_its_twin_receives_each_patch() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let mut paused = w.server.reactor()?;
    let (fast, _) = ws(&mut r)?;
    // One, two and five revisions: current, retained and evicted.
    for missed in [1, 2, 5] {
        let (slow, _) = ws(&mut paused)?;
        for n in 1..=missed {
            let balance = missed * 100 + n;
            w.balance(balance)?;
            let WorthFrame::Delta { changes, .. } = frame(&mut r, fast)? else {
                return Err("the fast twin missed a patch".into());
            };
            assert_eq!(
                changes.first().and_then(|v| v.pointer("/Update/patch")),
                Some(&json!({ "balance": balance }))
            );
        }
        assert_eq!(paused.next_timeout()?, Some(Duration::ZERO));
        let caught_up = frame(&mut paused, slow)?;
        if missed == 1 {
            assert!(matches!(caught_up, WorthFrame::Delta { .. }));
        } else {
            let WorthFrame::Reset { page, .. } = caught_up else {
                return Err(format!("{missed} missed: {caught_up:?}").into());
            };
            assert_eq!(
                page.pointer("/0/fields/balance"),
                Some(&json!(missed * 100 + missed))
            );
        }
        // Catching up leaves nothing owed and resumes sparse delivery.
        assert!(step(&mut paused, slow, &[])?.is_empty());
        assert_ne!(paused.next_timeout()?, Some(Duration::ZERO));
        w.balance(missed * 100 + 50)?;
        assert!(matches!(frame(&mut r, fast)?, WorthFrame::Delta { .. }));
        assert!(matches!(
            frame(&mut paused, slow)?,
            WorthFrame::Delta { .. }
        ));
        paused.disconnect(slow);
    }
    Ok(())
}

#[test]
fn every_change_wakes_the_reactor_again_after_it_catches_up() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let (first, _) = ws(&mut r)?;
    let (second, _) = ws(&mut r)?;
    while r.wait(Some(Duration::ZERO))? {}
    for balance in [61, 62, 63] {
        w.balance(balance)?;
        assert!(r.wait(SOON)?, "{balance}");
        for id in [first, second] {
            assert!(matches!(frame(&mut r, id)?, WorthFrame::Delta { .. }));
        }
        // Delivering a revision may raise one more turn, but then settles.
        let _delivered = r.wait(Some(Duration::ZERO))?;
        for id in [first, second] {
            assert!(step(&mut r, id, &[])?.is_empty());
        }
        assert!(!r.wait(Some(Duration::ZERO))?, "{balance}");
    }
    Ok(())
}

#[test]
fn every_drain_request_wakes_every_reactor_again() -> Test {
    let w = open()?;
    let mut reactors = [w.server.reactor()?, w.server.reactor()?];
    for r in &mut reactors {
        assert!(!r.wait(Some(Duration::ZERO))?);
    }
    for attempt in 0..3 {
        w.server.begin_drain();
        for r in &mut reactors {
            assert!(r.wait(SOON)?, "drain request {attempt} was lost");
            assert!(!r.wait(Some(Duration::ZERO))?);
        }
    }
    assert!(matches!(w.server.reactor(), Err(Error::Draining)));
    Ok(())
}
