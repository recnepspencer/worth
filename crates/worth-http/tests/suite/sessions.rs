//! A login's own end. It stops its requests and streams while the
//! principal stays active and other logins of the same principal go on.
use super::bank::*;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
    time::Duration,
};
use worth_http::*;
use worth_query_decl::Timestamp;
use worth_query_host::Pace;

const REVOKED: [u8; 8] = [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3];
const REVOKED_EVENT: &[u8] = b"data: \"Revoked\"\n\n";
const LIFETIME: Duration = Duration::from_secs(5);
/// `open` starts the clock at 100.
const EXPIRY: Timestamp = Timestamp::from_unix_micros(5_000_100);
const TICK: Duration = Duration::from_micros(1);

const PHONE: [u8; 16] = [1; 16];
const LAPTOP: [u8; 16] = [2; 16];

/// Every credential names the clerk. `is_session_active` deliberately says
/// nothing about expiry, so only the server can enforce it.
#[derive(Clone, Default)]
struct Logins(Arc<Mutex<Option<[u8; 16]>>>);

impl HttpAuthenticator for Logins {
    fn authenticate(&self, headers: &http::HeaderMap, _: Timestamp) -> Option<AuthenticatedCaller> {
        let login = |session_id, expires_at| AuthenticatedCaller {
            session_id,
            expires_at,
            ..caller(b"clerk")
        };
        Some(match headers.get("authorization")?.as_bytes() {
            b"Bearer verified" => login(None, None),
            b"Bearer short" => login(None, Some(EXPIRY)),
            b"Bearer phone" => login(Some(PHONE), None),
            b"Bearer laptop" => login(Some(LAPTOP), None),
            b"Bearer overlong" => caller(&[b'k'; 257]),
            b"Bearer longest" => caller(&[b'k'; 256]),
            _ => return None,
        })
    }

    fn is_session_active(&self, caller: &AuthenticatedCaller, _: Timestamp) -> bool {
        let ended = self.0.lock().unwrap_or_else(|e| e.into_inner());
        ended.is_none() || caller.session_id != *ended
    }
}

impl Logins {
    fn end(&self, session: [u8; 16]) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(session);
    }
}

fn bank() -> Test<(World, Logins)> {
    let mut w = open()?;
    let account = w.account;
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.paced_query::<Board, Json>("/board", Pace::immediate())?;
    routes.action::<Deposit, Json>("/deposit", move |d, input| {
        d.set(account, Account::BALANCE, input.amount)?;
        Ok(input.amount)
    })?;
    let logins = Logins::default();
    w.server = WorthHttpServer::new(
        w.home.clone(),
        routes,
        logins.clone(),
        HttpLimits::default(),
    )?;
    Ok((w, logins))
}

fn login(name: &str, bytes: Vec<u8>) -> Test<Vec<u8>> {
    Ok(String::from_utf8(bytes)?
        .replace("Bearer verified", &format!("Bearer {name}"))
        .into_bytes())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stream {
    Socket,
    Events,
}

fn stream(r: &mut Reactor<'_, Bank>, name: &str, kind: Stream) -> Test<ConnectionId> {
    let id = r.connect(None)?;
    let reset = match kind {
        Stream::Socket => {
            step(r, id, &login(name, upgrade())?)?;
            step(r, id, &binary(&subscribe())?)?
        }
        Stream::Events => {
            let get = request("GET", "/board", "Accept: text/event-stream\r\n", "");
            step(r, id, &login(name, get)?)?
        }
    };
    assert!(!reset.is_empty());
    Ok(id)
}

fn turn(r: &mut Reactor<'_, Bank>, id: ConnectionId) -> Test<(bool, Vec<u8>)> {
    let mut out = Vec::new();
    let closed = r.step(id, &[], &mut out)?.closed;
    Ok((closed, out))
}

fn status(r: &mut Reactor<'_, Bank>, name: &str) -> Test<Vec<u8>> {
    let id = r.connect(None)?;
    let out = step(r, id, &login(name, request("GET", "/board", "", ""))?)?;
    r.disconnect(id);
    Ok(out.split_at(12).0.to_vec())
}

#[test]
fn a_session_serves_until_the_tick_before_its_expiry_and_not_at_it() -> Test {
    for (kind, notice) in [
        (Stream::Socket, REVOKED.as_slice()),
        (Stream::Events, REVOKED_EVENT),
    ] {
        let (w, _) = bank()?;
        let mut r = w.server.reactor()?;
        let id = stream(&mut r, "short", kind)?;
        assert_eq!(r.next_timeout()?, Some(LIFETIME), "{kind:?}");
        w.clock.advance(LIFETIME.saturating_sub(TICK))?;
        w.balance(61)?;
        let (closed, delta) = turn(&mut r, id)?;
        assert!(!closed && !delta.is_empty() && delta != notice, "{kind:?}");
        assert_eq!(r.next_timeout()?, Some(TICK), "{kind:?}");
        assert_eq!(status(&mut r, "short")?, b"HTTP/1.1 200");

        // Nothing is queued, so only the timer can end the idle stream.
        w.clock.advance(TICK)?;
        assert_eq!(r.next_timeout()?, Some(Duration::ZERO), "{kind:?}");
        assert_eq!(turn(&mut r, id)?, (true, notice.to_vec()), "{kind:?}");
        assert_eq!(status(&mut r, "short")?, b"HTTP/1.1 401");
        assert_eq!(status(&mut r, "verified")?, b"HTTP/1.1 200");
        assert_eq!(
            worth_query_ops::OpsHome::new(&w.home).census()?.total(),
            0,
            "{kind:?}"
        );
    }
    Ok(())
}

#[test]
fn data_published_at_the_expiry_is_replaced_by_the_revocation() -> Test {
    let (w, _) = bank()?;
    let mut r = w.server.reactor()?;
    let id = stream(&mut r, "short", Stream::Socket)?;
    let other = stream(&mut r, "verified", Stream::Socket)?;
    w.clock.advance(LIFETIME)?;
    w.balance(61)?;
    assert_eq!(turn(&mut r, id)?, (true, REVOKED.to_vec()));
    let (closed, delta) = turn(&mut r, other)?;
    assert!(!closed && !delta.is_empty());
    Ok(())
}

#[test]
fn ending_one_login_closes_its_streams_and_leaves_its_siblings_open() -> Test {
    for kind in [Stream::Socket, Stream::Events] {
        let (w, logins) = bank()?;
        let mut r = w.server.reactor()?;
        let phone = stream(&mut r, "phone", kind)?;
        let laptop = stream(&mut r, "laptop", kind)?;
        logins.end(PHONE);
        // An idle stream hears of it no later than its next keepalive.
        let keepalive = r.next_timeout()?.ok_or("no keepalive")?;
        assert_eq!(keepalive, Duration::from_secs(30), "{kind:?}");
        w.clock.advance(keepalive)?;
        let (closed, notice) = turn(&mut r, phone)?;
        let expected = match kind {
            Stream::Socket => REVOKED.as_slice(),
            Stream::Events => REVOKED_EVENT,
        };
        assert_eq!((closed, notice.as_slice()), (true, expected), "{kind:?}");
        let (closed, ping) = turn(&mut r, laptop)?;
        assert!(!closed && !ping.is_empty(), "{kind:?}");
        w.balance(61)?;
        let (closed, delta) = turn(&mut r, laptop)?;
        assert!(!closed && !delta.is_empty() && delta != ping, "{kind:?}");
        assert_eq!(status(&mut r, "phone")?, b"HTTP/1.1 401");
        assert_eq!(status(&mut r, "laptop")?, b"HTTP/1.1 200");
    }
    Ok(())
}

#[test]
fn an_ended_login_is_cut_off_even_when_its_turn_leaves_nothing_to_write() -> Test {
    let (w, logins) = bank()?;
    let mut r = w.server.reactor()?;
    let phone = stream(&mut r, "phone", Stream::Socket)?;
    let laptop = stream(&mut r, "laptop", Stream::Socket)?;
    w.balance(61)?;
    logins.end(PHONE);
    // Unsubscribing drops the change this turn would have sent.
    let unsubscribe = binary(&WorthFrame::Unsubscribe)?;
    for (id, closed, sent) in [(phone, true, REVOKED.as_slice()), (laptop, false, &[])] {
        let mut out = Vec::new();
        assert_eq!(r.step(id, &unsubscribe, &mut out)?.closed, closed);
        assert_eq!(out, sent);
    }
    Ok(())
}

#[test]
fn a_session_that_expires_before_its_body_ends_commits_nothing() -> Test {
    for (waited, answer, balance) in [
        (LIFETIME.saturating_sub(TICK), 200, "\"balance\":77"),
        (LIFETIME, 401, "\"balance\":50"),
    ] {
        let (w, _) = bank()?;
        let mut r = w.server.reactor()?;
        let id = r.connect(None)?;
        let post = login("short", request("POST", "/deposit", "", "77"))?;
        let (first, last) = post.split_at(post.len() - 1);
        assert!(step(&mut r, id, first)?.is_empty());
        w.clock.advance(waited)?;
        let mut out = Vec::new();
        r.step(id, last, &mut out)?;
        assert!(out.starts_with(format!("HTTP/1.1 {answer} ").as_bytes()));
        let reader = r.connect(None)?;
        let board = step(&mut r, reader, &request("GET", "/board", "", ""))?;
        assert!(String::from_utf8(board)?.contains(balance), "{answer}");
    }
    Ok(())
}

/// Accepts a fixed number of bytes, then blocks.
struct Room(Vec<u8>, usize);
impl Write for Room {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.1 == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = bytes.len().min(self.1);
        self.0.extend_from_slice(bytes.split_at(n).0);
        self.1 -= n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_event_cut_short_by_a_drain_stops_at_the_expiry() -> Test {
    let (w, _) = bank()?;
    let mut r = w.server.reactor()?;
    let id = stream(&mut r, "short", Stream::Events)?;
    w.balance(61)?;
    let mut room = Room(Vec::new(), 9);
    assert!(r.step(id, &[], &mut room)?.wants_write);
    w.server.begin_drain();
    w.clock.advance(LIFETIME.saturating_sub(TICK))?;
    room.1 = 1;
    assert!(!r.step(id, &[], &mut room)?.closed);
    assert_eq!(room.0.len(), 10);
    assert_eq!(r.next_timeout()?, Some(TICK));
    w.clock.advance(TICK)?;
    room.1 = 1_000;
    assert!(r.step(id, &[], &mut room)?.closed);
    assert_eq!(room.0.len(), 10, "wrote past the expiry");
    Ok(())
}

#[test]
fn a_directory_key_over_its_bound_is_refused_even_when_registered() -> Test {
    let (w, _) = bank()?;
    for length in [256, 257] {
        w.home
            .govern(|tx| tx.set_principal(&vec![b'k'; length], true))?;
    }
    let mut r = w.server.reactor()?;
    for (name, answer) in [
        ("longest", b"HTTP/1.1 404"),
        ("overlong", b"HTTP/1.1 401"),
        ("nobody", b"HTTP/1.1 401"),
    ] {
        assert_eq!(status(&mut r, name)?, answer, "{name}");
    }
    Ok(())
}
