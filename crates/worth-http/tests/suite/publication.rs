use super::bank::*;
use std::{sync::mpsc, time::Duration};
use worth_http::*;
use worth_query_host::{Pace, Run, TickSpan};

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
                .act::<Update, _>(Run::Fresh, w.teller, None, |d| {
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
            .act::<Update, _>(Run::Fresh, w.teller, None, |d| d.relate::<BackedBy>(a, b))?
            .executed()?;
    }
    let quiet = step(&mut r, id, &[])?;
    w.balance(123)?;
    let now = step(&mut r, id, &[])?;
    w.clock.advance(Duration::from_micros(4999))?;
    let early = step(&mut r, id, &[])?;
    w.clock.advance(Duration::from_micros(1))?;
    let due = step(&mut r, id, &[])?;
    Ok(vec![first, quiet, now, early, due])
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
