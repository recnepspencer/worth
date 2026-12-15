//! Patience longer than any wall timestamp can reach never times a
//! handler out, and never refuses its request.
use super::*;

#[test]
fn unbounded_patience_answers_at_a_wall_timestamp() -> Test {
    let limits = HttpLimits {
        read_timeout: Duration::MAX,
        ..HttpLimits::default()
    };
    let (w, held) = held(limits)?;
    // A present-day wall clock, far from the epoch.
    w.clock.advance(Duration::from_secs(1_797_292_800))?;
    let mut r = w.server.reactor()?;
    let (a, call) = ask(&mut r, &held, "patient")?;
    assert!(call.now > Timestamp::from_unix_micros(1_700_000_000_000_000));
    assert_eq!(call.cancel.stopped(), None, "no deadline stops it");
    call.release()?;
    assert_eq!(reply(&mut r, a)?.0, echoed("patient"));
    Ok(())
}
