//! A caller whose standing lapses at a known instant, with no request to
//! prompt a check. The reactor wakes for that instant and closes the
//! idle stream then; standing refreshed before it moves the check later.
use super::bank::*;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use worth_http::*;
use worth_query_decl::Timestamp;
use worth_query_host::Pace;

const REVOKED: [u8; 8] = [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3];
/// `open` starts the clock at 100.
const START: i64 = 100;
const GRACE: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_micros(1);

/// Admits the clerk while the last refresh is fresh, as a revocation
/// cache stands until its watermark goes stale.
#[derive(Clone)]
struct Fresh(Arc<Mutex<Timestamp>>);

impl Fresh {
    fn until(&self) -> Timestamp {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn refresh(&self, now: Timestamp) -> Test {
        let micros = i64::try_from(GRACE.as_micros())?;
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) =
            Timestamp::from_unix_micros(now.unix_micros() + micros);
        Ok(())
    }
}

impl HttpAuthenticator for Fresh {
    fn authenticate(
        &self,
        headers: &http::HeaderMap,
        now: Timestamp,
    ) -> Option<AuthenticatedCaller> {
        (headers.get("authorization")?.as_bytes() == b"Bearer verified" && now < self.until())
            .then(|| caller(b"clerk"))
    }

    fn is_session_active(&self, _: &AuthenticatedCaller, now: Timestamp) -> bool {
        now < self.until()
    }

    fn standing_deadline(&self, _: &AuthenticatedCaller, _: Timestamp) -> Option<Timestamp> {
        Some(self.until())
    }
}

fn fresh_bank() -> Test<(World, Fresh)> {
    let mut w = open()?;
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.paced_query::<Board, Json>("/board", Pace::immediate())?;
    let fresh = Fresh(Arc::new(Mutex::new(Timestamp::from_unix_micros(START))));
    fresh.refresh(w.home.clock()?)?;
    w.server = WorthHttpServer::new(w.home.clone(), routes, fresh.clone(), HttpLimits::default())?;
    Ok((w, fresh))
}

fn socket(r: &mut Reactor<'_, Bank>) -> Test<ConnectionId> {
    let id = r.connect(None)?;
    step(r, id, &upgrade())?;
    assert!(!step(r, id, &binary(&subscribe())?)?.is_empty());
    Ok(id)
}

fn turn(r: &mut Reactor<'_, Bank>, id: ConnectionId) -> Test<(bool, Vec<u8>)> {
    let mut out = Vec::new();
    let closed = r.step(id, &[], &mut out)?.closed;
    Ok((closed, out))
}

fn status(r: &mut Reactor<'_, Bank>) -> Test<Vec<u8>> {
    let id = r.connect(None)?;
    let out = step(r, id, &request("GET", "/board", "", ""))?;
    r.disconnect(id);
    Ok(out.split_at(12).0.to_vec())
}

#[test]
fn an_idle_stream_closes_at_the_instant_its_standing_lapses() -> Test {
    let (w, _) = fresh_bank()?;
    let mut r = w.server.reactor()?;
    let id = socket(&mut r)?;
    // The lapse comes before the 30 second keepalive, so it sets the wake.
    assert_eq!(r.next_timeout()?, Some(GRACE));
    w.clock.advance(GRACE.saturating_sub(TICK))?;
    assert_eq!(r.next_timeout()?, Some(TICK));
    assert_eq!(turn(&mut r, id)?, (false, Vec::new()));
    assert_eq!(status(&mut r)?, b"HTTP/1.1 200");

    w.clock.advance(TICK)?;
    assert_eq!(r.next_timeout()?, Some(Duration::ZERO));
    assert_eq!(turn(&mut r, id)?, (true, REVOKED.to_vec()));
    assert_eq!(status(&mut r)?, b"HTTP/1.1 401");
    Ok(())
}

#[test]
fn standing_refreshed_before_it_lapses_moves_the_wake_and_keeps_the_stream() -> Test {
    let (w, fresh) = fresh_bank()?;
    let mut r = w.server.reactor()?;
    let id = socket(&mut r)?;
    w.clock.advance(GRACE.saturating_sub(TICK))?;
    fresh.refresh(w.home.clock()?)?;
    // The reactor still wakes at the old instant, finds the caller
    // standing, and waits for the new one.
    w.clock.advance(TICK)?;
    assert_eq!(r.next_timeout()?, Some(GRACE.saturating_sub(TICK)));
    assert_eq!(turn(&mut r, id)?, (false, Vec::new()));
    w.balance(61)?;
    let (closed, delta) = turn(&mut r, id)?;
    assert!(!closed && !delta.is_empty() && delta != REVOKED);
    assert_eq!(status(&mut r)?, b"HTTP/1.1 200");

    w.clock.advance(GRACE)?;
    assert_eq!(turn(&mut r, id)?, (true, REVOKED.to_vec()));
    Ok(())
}
