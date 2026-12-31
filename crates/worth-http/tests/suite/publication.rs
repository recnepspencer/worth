use super::bank::*;
use std::{sync::mpsc, time::Duration};
use worth_http::*;
use worth_query_host::{GrantTarget, Pace, Run, TickSpan};
use worth_query_ops::{OpsSessionExt, PinnedSnapshotOpsExt};

#[test]
fn a_stalled_delta_remains_authorized_during_hidden_relation_publication() -> Test {
    let w = open()?;
    let teller = w.home.session(w.teller)?;
    let a = create(&teller, HIDDEN, 20)?;
    let b = create(&teller, HIDDEN, 30)?;
    let viewer = w.home.session(w.clerk)?;
    let mut r = w.server.reactor()?;
    let (id, _) = sse(&mut r)?;
    w.balance(123)?;
    assert!(r.step(id, &[], &mut Stalled)?.wants_write);
    let before = viewer.pin()?.disclosure_fingerprint()?;

    // The teller sees the hidden edit. Hold the commit in its data
    // callback while a different audience resumes a short write.
    let changes = teller.changes()?;
    let (published, ready) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let wait = std::sync::Mutex::new(Some(wait));
    let bound = Duration::from_secs(5);
    changes.on_dirty(move || {
        if let Ok(mut held) = wait.lock()
            && let Some(wait) = held.take()
        {
            assert!(published.send(()).is_ok());
            assert!(wait.recv_timeout(bound).is_ok());
        }
    })?;
    std::thread::scope(|scope| -> Test {
        let commit = scope.spawn(|| {
            teller
                .act(Run::fresh(w.teller, Update {}), |d, _| {
                    d.set(a, Account::BALANCE, 21)?;
                    d.relate::<BackedBy>(a, b)
                })
                .and_then(|a| a.executed())
        });
        ready.recv_timeout(bound)?;
        let after = viewer.pin()?.disclosure_fingerprint()?;
        let mut out = Vec::new();
        let progress = r.step(id, &[], &mut out)?;
        resume.send(())?;
        commit.join().map_err(|_| "publisher panicked")??;
        assert_ne!(before, after);
        assert!(
            !progress.closed && out.starts_with(b"data: {\"Delta\":"),
            "{out:?}"
        );
        Ok(())
    })?;
    drop(changes);
    Ok(())
}

fn paced(hidden: bool, pace: Pace) -> Test<Vec<Vec<u8>>> {
    let w = world(HttpLimits::default(), pace, || {})?;
    let teller = w.home.session(w.teller)?;
    let a = create(&teller, HIDDEN, 20)?;
    let b = create(&teller, HIDDEN, 30)?;
    let mut r = w.server.reactor()?;
    let (id, first) = sse(&mut r)?;
    if hidden {
        teller
            .act(Run::fresh(w.teller, Update {}), |d, _| {
                d.relate::<BackedBy>(a, b)
            })?
            .executed()?;
    }
    let quiet = step(&mut r, id, &[])?;
    w.balance(123)?;
    let now = step(&mut r, id, &[])?;
    assert_eq!(r.next_timeout()?, Some(Duration::from_micros(5000)));
    w.clock.advance(Duration::from_micros(4999))?;
    assert_eq!(r.next_timeout()?, Some(Duration::from_micros(1)));
    // A late join shares the pending edit. Reopening would expose it early.
    let (late, reset) = sse(&mut r)?;
    assert_eq!(reset, first);
    let early = step(&mut r, id, &[])?;
    w.clock.advance(Duration::from_micros(1))?;
    let due = step(&mut r, id, &[])?;
    assert_eq!(step(&mut r, late, &[])?, due);
    Ok(vec![first, quiet, now, early, due])
}

#[test]
fn branch_refusal_precedes_decoding_subscription_parameters() -> Test {
    let w = open()?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Branch(worth_query_host::MAIN),
            worth_query_host::grant_named(b"enter"),
        )
    })?;
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    step(&mut r, id, &upgrade())?;
    let malformed = WorthFrame::Subscribe {
        path: "/board".into(),
        params: serde_json::json!(1),
    };
    let refused = step(&mut r, id, &binary(&malformed)?)?;
    let WorthFrame::Answer(problem) = WorthBin::decode(payload(&refused)?)? else {
        return Err("expected branch refusal".into());
    };
    assert_eq!(problem.get("status"), Some(&serde_json::json!(404)));
    Ok(())
}

#[test]
fn a_join_after_revocation_opens_a_fresh_page_before_the_old_peer_polls() -> Test {
    let w = open()?;
    let mut r = w.server.reactor()?;
    let (old, _) = ws(&mut r)?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(MAIN_SCOPE),
            worth_query_host::grant_named(b"scope"),
        )
    })?;
    let (fresh, reset) = ws(&mut r)?;
    let WorthFrame::Reset { page, .. } = WorthBin::decode(payload(&reset)?)? else {
        return Err("missing fresh reset".into());
    };
    assert_eq!(page, serde_json::json!([]));
    assert!(r.step(old, &[], &mut Vec::new())?.closed);
    assert_eq!(step(&mut r, fresh, &masked(0x89, b"ok")?)?, b"\x8a\x02ok");
    Ok(())
}

#[test]
fn silent_adoption_preserves_the_debounce_and_trailing_throttle_transcripts() -> Test {
    let window = TickSpan::new(5000).ok_or("window")?;
    for pace in [Pace::debounce(window), Pace::throttle(window, false)] {
        let baseline = paced(false, pace)?;
        assert!(
            matches!(baseline.as_slice(),[_,quiet,now,early,due] if quiet.is_empty() && now.is_empty() && early.is_empty() && due.starts_with(b"data: {\"Delta\":"))
        );
        for (index, (actual, expected)) in paced(true, pace)?.iter().zip(baseline).enumerate() {
            assert_eq!(
                std::str::from_utf8(actual)?,
                std::str::from_utf8(&expected)?,
                "step {index}"
            );
        }
    }
    Ok(())
}

#[test]
fn settling_a_shared_debounce_notifies_the_other_reactor_after_its_timer_disappears() -> Test {
    let delay = Duration::from_micros(5_000);
    let w = world(
        HttpLimits::default(),
        Pace::debounce(TickSpan::new(5_000).ok_or("span")?),
        || {},
    )?;
    let mut a = w.server.reactor()?;
    let mut b = w.server.reactor()?;
    let (first, initial) = sse(&mut a)?;
    let (other, same) = sse(&mut b)?;
    assert_eq!(same, initial);
    w.balance(123)?;
    assert!(b.wait(Some(Duration::ZERO))?);
    assert!(step(&mut a, first, &[])?.is_empty());
    assert!(step(&mut b, other, &[])?.is_empty());
    assert_eq!(b.next_timeout()?, Some(delay));
    assert!(!b.wait(Some(Duration::ZERO))?);
    w.clock.advance(delay)?;
    let delta = step(&mut a, first, &[])?;
    assert!(delta.starts_with(b"data: {\"Delta\":"));
    assert_eq!(b.next_timeout()?, Some(Duration::ZERO));
    assert!(b.wait(Some(Duration::ZERO))?);
    assert_eq!(step(&mut b, other, &[])?, delta);
    assert_ne!(b.next_timeout()?, Some(Duration::ZERO));
    assert!(step(&mut b, other, &[])?.is_empty());
    Ok(())
}
