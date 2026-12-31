//! Protocol handlers that may block, and what their peers see meanwhile.
use super::{bank::*, transport};
use bytes::Bytes;
use http::{Method, Response};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::Duration,
};
use worth_http::*;
use worth_query_decl::Timestamp;
use worth_query_host::{CancellationToken, ExecutionStop};
mod unbounded;

/// Only a defect waits this long.
const PATIENCE: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(50);

/// One handler that has started. It returns once this is released.
struct Held {
    body: Bytes,
    now: Timestamp,
    cancel: CancellationToken,
    release: Sender<()>,
}

impl Held {
    fn release(self) -> Test {
        Ok(self.release.send(())?)
    }
}

/// The bank's home with `/slow`, which echoes its body once released.
fn held(limits: HttpLimits) -> Test<(World, Receiver<Held>)> {
    let mut w = open()?;
    let (entered, held) = mpsc::channel();
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.query::<Board, Json>("/board")?;
    routes.async_protocol_route(Method::POST, "/slow", 64, move |_, body, now, cancel| {
        let (release, released) = mpsc::channel();
        entered
            .send(Held {
                body: body.clone(),
                now,
                cancel: cancel.clone(),
                release,
            })
            .map_err(|_| Error::Transport)?;
        released
            .recv_timeout(PATIENCE)
            .map_err(|_| Error::Deadline)?;
        assert_ne!(body, "panic", "the handler was told to panic");
        Ok(Response::new(body))
    })?;
    w.server = WorthHttpServer::new(w.home.clone(), routes, Auth, limits)?;
    Ok((w, held))
}

fn slow(body: &str) -> Vec<u8> {
    format!(
        "POST /slow HTTP/1.1\r\nHost: bank\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn echoed(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nCache-Control: private, no-store\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// Send one slow request on a new connection and wait for its handler.
fn ask(r: &mut Reactor<'_, Bank>, held: &Receiver<Held>, body: &str) -> Test<(ConnectionId, Held)> {
    let id = r.connect(None)?;
    assert!(step(r, id, &slow(body))?.is_empty());
    let call = held.recv_timeout(PATIENCE)?;
    assert_eq!(call.body, body);
    Ok((id, call))
}

/// Run the reactor until this connection is sent something.
fn reply(r: &mut Reactor<'_, Bank>, id: ConnectionId) -> Test<(String, Progress)> {
    loop {
        let mut out = Vec::new();
        let progress = r.step(id, &[], &mut out)?;
        if !out.is_empty() || progress.closed {
            return Ok((String::from_utf8(out)?, progress));
        }
        if !r.wait(Some(PATIENCE))? {
            return Err("the reactor was never woken".into());
        }
    }
}

fn board(r: &mut Reactor<'_, Bank>) -> Test<String> {
    let id = r.connect(None)?;
    let out = step(r, id, &request("GET", "/board", "", ""))?;
    r.disconnect(id);
    Ok(String::from_utf8(out)?)
}

#[test]
fn five_handlers_run_together_and_the_sixth_waits_for_a_slot() -> Test {
    let (w, held) = held(HttpLimits {
        protocol_handlers: 5,
        ..Default::default()
    })?;
    let mut r = w.server.reactor()?;
    let mut running = Vec::new();
    for _ in 0..5 {
        running.push(ask(&mut r, &held, "held")?.1);
    }
    let id = r.connect(None)?;
    step(&mut r, id, &slow("queued"))?;
    assert!(matches!(
        held.recv_timeout(QUIET),
        Err(RecvTimeoutError::Timeout)
    ));
    running.pop().ok_or("no handler")?.release()?;
    held.recv_timeout(PATIENCE)?.release()?;
    for call in running {
        call.release()?;
    }
    Ok(())
}

#[test]
fn a_blocked_handler_delays_no_other_connection() -> Test {
    let (w, held) = held(HttpLimits::default())?;
    let mut r = w.server.reactor()?;
    let (live, _) = ws(&mut r)?;
    let (a, call) = ask(&mut r, &held, "first")?;
    assert_eq!(call.now, Timestamp::from_unix_micros(100));
    for balance in 1..=50 {
        w.balance(balance)?;
        let reply = board(&mut r)?;
        assert!(reply.starts_with("HTTP/1.1 200 "), "{reply}");
        assert!(
            reply.contains(&format!("\"balance\":{balance},")),
            "{reply}"
        );
        let frame = WorthBin::decode(payload(&step(&mut r, live, &[])?)?)?;
        let WorthFrame::Delta { changes, .. } = frame else {
            return Err(format!("{balance}: {frame:?}").into());
        };
        assert_eq!(
            changes.first().and_then(|v| v.pointer("/Update/patch")),
            Some(&json!({ "balance": balance }))
        );
    }
    assert!(step(&mut r, a, &[])?.is_empty());
    call.release()?;
    assert_eq!(reply(&mut r, a)?.0, echoed("first"));
    // The connection carries on, with its lane free for the next request.
    assert!(step(&mut r, a, &slow("second"))?.is_empty());
    held.recv_timeout(PATIENCE)?.release()?;
    assert_eq!(reply(&mut r, a)?.0, echoed("second"));
    Ok(())
}

#[test]
fn an_abandoned_answer_never_reaches_the_connection_that_takes_its_place() -> Test {
    for expires in [false, true] {
        let limits = HttpLimits {
            read_timeout: Duration::from_secs(3),
            ..HttpLimits::default()
        };
        let (w, held) = held(limits)?;
        let mut r = w.server.reactor()?;
        let (a, late) = ask(&mut r, &held, "late")?;
        assert_eq!(r.next_timeout()?, Some(limits.read_timeout));
        assert_eq!(late.cancel.stopped(), None);
        if expires {
            w.clock.advance(Duration::from_micros(2_999_999))?;
            assert!(step(&mut r, a, &[])?.is_empty());
            assert_eq!(r.next_timeout()?, Some(Duration::from_micros(1)));
            w.clock.advance(Duration::from_micros(1))?;
            assert_eq!(r.next_timeout()?, Some(Duration::ZERO));
            // The deadline alone makes the connection due.
            assert!(!r.wait(None)?);
            assert_eq!(r.next_timeout()?, Some(Duration::ZERO));
            let (bytes, progress) = reply(&mut r, a)?;
            assert!(bytes.is_empty() && progress.closed);
        } else {
            r.disconnect(a);
        }
        let stop = late.cancel.stopped().map(|stop| stop.stop());
        let expected = [ExecutionStop::Cancelled, ExecutionStop::TimedOut];
        assert_eq!(stop.as_ref(), expected.get(usize::from(expires)));
        let (c, call) = ask(&mut r, &held, "current")?;
        assert_eq!(call.cancel.stopped(), None);
        late.release()?;
        assert!(r.wait(Some(PATIENCE))?);
        assert!(step(&mut r, c, &[])?.is_empty(), "expires: {expires}");
        call.release()?;
        assert_eq!(reply(&mut r, c)?.0, echoed("current"));
        // Nothing is left to time out but the idle connection itself.
        assert!(step(&mut r, c, &[])?.is_empty());
        assert_eq!(r.next_timeout()?, Some(limits.read_timeout));
        // A step enforces the deadline by itself, without a wait first.
        assert!(step(&mut r, c, &slow("again"))?.is_empty());
        let again = held.recv_timeout(PATIENCE)?;
        w.clock.advance(limits.read_timeout)?;
        assert!(r.step(c, &[], &mut Vec::new())?.closed);
        again.release()?;
    }
    Ok(())
}

#[test]
fn a_handler_counts_as_a_request_until_it_returns() -> Test {
    let limits = HttpLimits {
        max_concurrent_requests: 1,
        ..HttpLimits::default()
    };
    let (w, held) = held(limits)?;
    let mut r = w.server.reactor()?;
    let (a, call) = ask(&mut r, &held, "only")?;
    r.disconnect(a);
    assert!(call.cancel.is_cancelled());
    assert!(board(&mut r)?.starts_with("HTTP/1.1 503 "));
    call.release()?;
    assert!(r.wait(Some(PATIENCE))?);
    assert!(board(&mut r)?.starts_with("HTTP/1.1 200 "));
    let (a, call) = ask(&mut r, &held, "last")?;
    r.disconnect(a);
    assert!(matches!(
        w.server.shutdown(Duration::ZERO),
        Err(Error::Deadline)
    ));
    assert!(r.wait(Some(PATIENCE))?); // Consume begin_drain() wake first.
    call.release()?;
    assert!(r.wait(Some(PATIENCE))?);
    Ok(w.server.shutdown(Duration::ZERO)?)
}

#[test]
fn a_panicking_handler_costs_only_its_own_connection() -> Test {
    let (w, held) = held(HttpLimits::default())?;
    let mut r = w.server.reactor()?;
    let (bystander, call) = ask(&mut r, &held, "bystander")?;
    // More panics than there are threads to lose.
    for _ in 0..6 {
        let (a, doomed) = ask(&mut r, &held, "panic")?;
        doomed.release()?;
        let (bytes, progress) = reply(&mut r, a)?;
        assert!(bytes.starts_with("HTTP/1.1 500 "), "{bytes}");
        assert!(bytes.contains("\"code\":\"INTERNAL\"") && progress.closed);
        assert!(!bytes.contains("told to panic"));
    }
    assert!(step(&mut r, bystander, &[])?.is_empty());
    call.release()?;
    assert_eq!(reply(&mut r, bystander)?.0, echoed("bystander"));
    Ok(())
}

#[test]
fn answered_requests_retain_nothing() -> Test {
    const REQUESTS: usize = 64;
    let (w, held) = held(HttpLimits::default())?;
    let mut r = w.server.reactor()?;
    let mut outcome = Ok(());
    let mut serve = || {
        let stats = allocation_counter::measure(|| {
            outcome = (0..REQUESTS).try_for_each(|_| -> Test {
                let (id, call) = ask(&mut r, &held, "brief")?;
                call.release()?;
                reply(&mut r, id)?;
                r.disconnect(id);
                Ok(())
            });
        });
        stats.bytes_current
    };
    serve();
    let each = serve() / i64::try_from(REQUESTS)?;
    outcome?;
    // This counts one thread, so about 900 bytes that the handler's thread
    // frees still show here. Graph nodes for each request would add 2,700.
    assert!(each < 1_800, "{each} bytes for each request");
    Ok(())
}

#[test]
fn a_queued_request_whose_peer_left_is_never_run() -> Test {
    let (w, held) = held(HttpLimits::default())?;
    let mut r = w.server.reactor()?;
    let mut running = Vec::new();
    let queued = loop {
        let id = r.connect(None)?;
        assert!(step(&mut r, id, &slow(&format!("{}", running.len())))?.is_empty());
        match held.recv_timeout(Duration::from_secs(1)) {
            Ok(call) => running.push((id, call)),
            Err(RecvTimeoutError::Timeout) => break id,
            Err(e) => return Err(e.into()),
        }
        assert!(running.len() < 64, "the handlers have no bound");
    };
    r.disconnect(queued);
    for (id, call) in running {
        let body = String::from_utf8(call.body.to_vec())?;
        call.release()?;
        assert_eq!(reply(&mut r, id)?.0, echoed(&body));
    }
    let (_, next) = ask(&mut r, &held, "next")?;
    next.release()
}

#[test]
fn a_drain_waits_for_a_pending_answer() -> Test {
    let (w, held) = held(HttpLimits::default())?;
    let mut r = w.server.reactor()?;
    let (a, call) = ask(&mut r, &held, "admitted")?;
    w.server.begin_drain();
    assert!(step(&mut r, a, &[])?.is_empty());
    assert!(!call.cancel.is_cancelled());
    call.release()?;
    let (bytes, progress) = reply(&mut r, a)?;
    assert_eq!(bytes, echoed("admitted"));
    assert!(progress.closed);
    Ok(())
}

#[test]
fn a_pipelined_request_waits_behind_a_pending_answer() -> Test {
    let (w, held) = held(HttpLimits::default())?;
    let mut r = w.server.reactor()?;
    let a = r.connect(None)?;
    let mut sent = slow("ahead");
    let first = sent.len();
    sent.extend(request("GET", "/board", "", ""));
    let mut out = Vec::new();
    assert_eq!(r.step(a, &sent, &mut out)?.consumed, first);
    let (_, rest) = sent.split_at(first);
    assert_eq!(r.step(a, rest, &mut out)?.consumed, 0);
    assert!(out.is_empty());
    held.recv_timeout(PATIENCE)?.release()?;
    assert_eq!(reply(&mut r, a)?.0, echoed("ahead"));
    assert!(step(&mut r, a, rest)?.starts_with(b"HTTP/1.1 200 "));
    Ok(())
}

type Stream = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

#[test]
fn a_listener_serves_around_a_blocked_handler_and_notices_its_peer_leave() -> Test {
    // Short, because the listener sleeps through a deadline in real time.
    let limits = HttpLimits {
        read_timeout: Duration::from_millis(100),
        ..HttpLimits::default()
    };
    let (w, held) = held(limits)?;
    let (tls, config) = transport::configs()?;
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let addr = listener.local_addr()?;
    let dial = |sent: &[u8]| -> Test<Stream> {
        let socket = TcpStream::connect_timeout(&addr, PATIENCE)?;
        socket.set_read_timeout(Some(PATIENCE))?;
        let conn = rustls::ClientConnection::new(config.clone(), "localhost".try_into()?)?;
        let mut stream = rustls::StreamOwned::new(conn, socket);
        stream.write_all(sent)?;
        stream.flush()?;
        Ok(stream)
    };
    let pair = |body| [slow(body), request("GET", "/board", "", "")].concat();
    let r = w.server.reactor()?;
    let client = || -> Test {
        let leaving = dial(&pair("leaving"))?;
        let left = held.recv_timeout(PATIENCE)?;
        let mut staying = dial(&pair("staying"))?;
        let stayed = held.recv_timeout(PATIENCE)?;
        let mut other = dial(&request("GET", "/board", "Connection: close\r\n", ""))?;
        let mut page = [0; 12];
        other.read_exact(&mut page)?;
        assert_eq!(&page, b"HTTP/1.1 200");
        // Requests sent behind the pending one are kept, and do not hide
        // the end.
        staying.write_all(&request("GET", "/board", "", ""))?;
        staying.flush()?;
        drop(leaving);
        for _ in 0..100 {
            if left.cancel.is_cancelled() {
                break;
            }
            assert_eq!(
                held.recv_timeout(QUIET).err(),
                Some(RecvTimeoutError::Timeout)
            );
        }
        assert!(left.cancel.is_cancelled());
        left.release()?;
        assert!(!stayed.cancel.is_cancelled());
        stayed.release()?;
        let mut answer = vec![0; echoed("staying").len()];
        staying.read_exact(&mut answer)?;
        assert_eq!(String::from_utf8(answer)?, echoed("staying"));
        let mut pages = String::new();
        while pages.matches("HTTP/1.1 200").count() < 2 {
            let mut some = [0; 1024];
            let n = staying.read(&mut some)?;
            pages.push_str(std::str::from_utf8(some.get(..n).ok_or("range")?)?);
        }
        drop((staying, other));
        // Nothing but its own deadline is left to wake the listener.
        let mut expiring = dial(&slow("expiring"))?;
        let expired = held.recv_timeout(PATIENCE)?;
        w.clock.advance(limits.read_timeout)?;
        assert_eq!(
            expiring.read(&mut page).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::UnexpectedEof)
        );
        assert!(expired.cancel.is_cancelled());
        expired.release()
    };
    std::thread::scope(|scope| -> Test {
        let server = scope.spawn(move || r.serve(listener, &tls));
        let result = client();
        w.server.begin_drain();
        server.join().map_err(|_| "listener failed")??;
        result
    })
}

#[test]
fn configured_keepalive_rearms_after_each_ping() -> Test {
    let interval = Duration::from_secs(7);
    let (w, _) = held(HttpLimits {
        keepalive_timeout: interval,
        ..Default::default()
    })?;
    let mut r = w.server.reactor()?;
    let (id, _) = ws(&mut r)?;
    for _ in 0..2 {
        assert_eq!(r.next_timeout()?, Some(interval));
        w.clock.advance(interval)?;
        assert_eq!(step(&mut r, id, &[])?, [0x89, 0]);
    }
    Ok(())
}
