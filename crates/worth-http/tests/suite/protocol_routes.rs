//! Endpoints that authenticate the message itself and open no session.
use super::bank::*;
use bytes::Bytes;
use http::{Method, Response, StatusCode};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use worth_http::*;
use worth_query_decl::Timestamp;
use worth_query_host::{Pace, MAIN};

const CAP: usize = 16;

#[derive(Debug, Eq, PartialEq)]
struct Seen {
    method: Method,
    target: String,
    signature: Option<Vec<u8>>,
    body: Bytes,
    now: Timestamp,
}

type Log = Arc<Mutex<Vec<Seen>>>;

fn read(log: &Log) -> Test<Vec<Seen>> {
    Ok(std::mem::take(&mut *log.lock().map_err(|_| "log")?))
}

/// The bank's home behind one `/hook` that records what it is given.
fn hooked(limits: HttpLimits) -> Test<(World, Log)> {
    let mut w = open()?;
    let log = Log::default();
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.query::<Board>("/board")?;
    for method in [Method::GET, Method::POST] {
        let log = log.clone();
        routes.protocol_route(method, "/hook", CAP, move |head, body, now| {
            log.lock().map_err(|_| Error::Transport)?.push(Seen {
                method: head.method.clone(),
                target: head.uri.to_string(),
                signature: head.headers.get("x-signature").map(|v| v.as_bytes().into()),
                body: body.clone(),
                now,
            });
            Ok(Response::new(body))
        })?;
    }
    w.server = WorthHttpServer::new(w.home.clone(), routes, Auth, limits)?;
    Ok((w, log))
}

fn message(method: &str, target: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!("{method} {target} HTTP/1.1\r\nHost: bank\r\n{headers}\r\n");
    [head.as_bytes(), body].concat()
}

fn send(r: &mut Reactor<'_, Bank>, bytes: &[u8]) -> Test<(usize, Vec<u8>)> {
    let id = r.connect(None)?;
    let mut out = Vec::new();
    let consumed = r.step(id, bytes, &mut out)?.consumed;
    r.disconnect(id);
    Ok((consumed, out))
}

fn status(reply: &[u8]) -> Test<u16> {
    let code = reply.get(9..12).ok_or("no status line")?;
    Ok(std::str::from_utf8(code)?.parse()?)
}

#[test]
fn a_handler_reads_the_exact_message_and_the_homes_time_without_credentials() -> Test {
    let (w, log) = hooked(HttpLimits::default())?;
    w.clock.advance(Duration::from_micros(23))?;
    let mut r = w.server.reactor()?;
    // Not UTF-8, not JSON, and with line ends a parser might normalise.
    let body = b"\r\n\xff\x00{ \"a\" :1}\n";
    let fixed = message(
        "POST",
        "/hook?b=%2F&a=1+2",
        &format!("X-Signature: \u{e9}\r\nContent-Length: {}\r\n", body.len()),
        body,
    );
    let (a, b) = body.split_at(5);
    let mut chunked = message(
        "POST",
        "/hook?b=%2F&a=1+2",
        "X-Signature: \u{e9}\r\nTransfer-Encoding: chunked\r\n",
        b"",
    );
    for part in [a, b, b""] {
        chunked.extend_from_slice(format!("{:x}\r\n", part.len()).as_bytes());
        chunked.extend_from_slice(part);
        chunked.extend_from_slice(b"\r\n");
    }
    for sent in [fixed, chunked] {
        let id = r.connect(None)?;
        let mut out = Vec::new();
        for byte in sent.chunks(1) {
            out.extend(step(&mut r, id, byte)?);
        }
        assert_eq!(
            read(&log)?,
            [Seen {
                method: Method::POST,
                target: "/hook?b=%2F&a=1+2".into(),
                signature: Some("\u{e9}".as_bytes().into()),
                body: Bytes::from_static(body),
                now: Timestamp::from_unix_micros(123),
            }]
        );
        let mut reply = format!(
            "HTTP/1.1 200 OK\r\nCache-Control: private, no-store\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        reply.extend_from_slice(body);
        assert_eq!(out, reply);
        // The connection carries on, and a GET reaches its own handler.
        let get = step(&mut r, id, &message("GET", "/hook", "", b""))?;
        assert_eq!(status(&get)?, 200);
        let seen = read(&log)?;
        assert_eq!(seen.first().map(|s| &s.method), Some(&Method::GET));
    }
    assert_eq!(worth_query_ops::OpsHome::new(&w.home).census()?.total(), 0);
    Ok(())
}

#[test]
fn a_route_must_fit_at_startup_and_excess_bytes_are_refused_before_reading() -> Test {
    assert!(
        matches!(hooked(HttpLimits { max_body_bytes: CAP - 1, ..Default::default() }), Err(e) if matches!(e.downcast_ref::<Error>(), Some(Error::Configuration)))
    );
    let mut bodyless = WorthHttpRouter::<Bank>::new();
    bodyless.protocol_route(Method::GET, "/status", CAP, |_, body, _| {
        Ok(Response::new(body))
    })?;
    assert_eq!(bodyless.required_body_bytes(), 0);
    for max_body_bytes in [CAP, 1 << 20] {
        let cap = CAP;
        let limits = HttpLimits {
            max_body_bytes,
            ..HttpLimits::default()
        };
        let (w, log) = hooked(limits)?;
        let mut r = w.server.reactor()?;
        let chunked = "Transfer-Encoding: chunked\r\n";
        for (headers, size) in [
            (format!("Content-Length: {}\r\n", cap + 1), String::new()),
            (chunked.into(), format!("{:x}\r\n", cap + 1)),
        ] {
            let head = message("POST", "/hook", &headers, size.as_bytes());
            let sent = [head.clone(), vec![b'x'; cap + 1]].concat();
            let (consumed, reply) = send(&mut r, &sent)?;
            assert_eq!((consumed, status(&reply)?), (head.len(), 413), "{headers}");
        }
        // A total over the limit is refused at the chunk that crosses it.
        let full = vec![b'x'; cap];
        let mut sent = message("POST", "/hook", chunked, format!("{cap:x}\r\n").as_bytes());
        sent.extend_from_slice(&full);
        sent.extend_from_slice(b"\r\n1\r\n");
        let read_to = sent.len();
        sent.extend_from_slice(b"x\r\n0\r\n\r\n");
        let (consumed, reply) = send(&mut r, &sent)?;
        assert_eq!((consumed, status(&reply)?), (read_to, 413));
        assert_eq!(read(&log)?, []);
        let exact = format!("Content-Length: {cap}\r\n");
        let exact = message("POST", "/hook", &exact, &full);
        assert_eq!(status(&send(&mut r, &exact)?.1)?, 200);
        assert_eq!(read(&log)?.len(), 1);
    }
    Ok(())
}

#[test]
fn unfinished_protocol_requests_count_against_the_request_limit() -> Test {
    let limits = HttpLimits {
        max_concurrent_requests: 1,
        ..HttpLimits::default()
    };
    let (w, log) = hooked(limits)?;
    let mut r = w.server.reactor()?;
    let slow = r.connect(None)?;
    step(
        &mut r,
        slow,
        &message("POST", "/hook", "Content-Length: 2\r\n", b"a"),
    )?;
    let get = message("GET", "/hook", "", b"");
    assert_eq!(status(&send(&mut r, &get)?.1)?, 503);
    assert_eq!(status(&step(&mut r, slow, b"b")?)?, 200);
    assert_eq!(status(&send(&mut r, &get)?.1)?, 200);
    assert_eq!(read(&log)?.len(), 2);
    Ok(())
}

#[test]
fn only_the_mounted_methods_reach_a_handler_and_none_may_upgrade() -> Test {
    let mut w = open()?;
    let mut routes = WorthHttpRouter::<Bank>::new();
    routes.query::<Board>("/board")?;
    routes.protocol_route(Method::POST, "/hook", CAP, |_, body, _| {
        Ok(Response::new(body))
    })?;
    w.server = WorthHttpServer::new(w.home.clone(), routes, Auth, HttpLimits::default())?;
    let mut r = w.server.reactor()?;
    let upgrade = "Connection: Upgrade\r\nUpgrade: websocket\r\n";
    for (method, target, headers, expected) in [
        ("POST", "/hook", "", 200),
        ("GET", "/hook", "", 404),
        ("GET", "/hook", AUTH, 404),
        ("POST", "/hook", upgrade, 400),
        ("POST", "/hook/", "", 401),
        ("GET", "/board", "", 401),
    ] {
        let reply = send(&mut r, &message(method, target, headers, b""))?.1;
        assert_eq!(status(&reply)?, expected, "{method} {target} {headers}");
    }
    Ok(())
}

type Reply = fn() -> Result<Response<Bytes>, Error>;

#[test]
fn a_reply_keeps_the_handlers_status_and_headers_but_not_its_framing() -> Test {
    let built = |reply: Reply| -> Test<String> {
        let mut w = open()?;
        let mut routes = WorthHttpRouter::<Bank>::new();
        routes.protocol_route(Method::GET, "/hook", 0, move |_, _, _| reply())?;
        w.server = WorthHttpServer::new(w.home.clone(), routes, Auth, HttpLimits::default())?;
        let get = message("GET", "/hook", "Connection: close\r\n", b"");
        Ok(String::from_utf8(send(&mut w.server.reactor()?, &get)?.1)?)
    };
    fn with(name: &'static str, value: &'static str) -> Result<Response<Bytes>, Error> {
        let reply = Response::builder().header(name, value);
        reply
            .body(Bytes::from_static(b"ok"))
            .map_err(|_| Error::Encoding)
    }
    fn bare(status: StatusCode, body: &'static [u8]) -> Result<Response<Bytes>, Error> {
        let mut reply = Response::new(Bytes::from_static(body));
        *reply.status_mut() = status;
        Ok(reply)
    }
    let redirect = built(|| {
        Response::builder()
            .status(302)
            .header("location", "https://bank.example/")
            .header("set-cookie", "a=1")
            .header("set-cookie", "b=2")
            .header("cache-control", "no-cache")
            .body(Bytes::new())
            .map_err(|_| Error::Encoding)
    })?;
    assert_eq!(
        redirect,
        "HTTP/1.1 302 Found\r\nlocation: https://bank.example/\r\nset-cookie: a=1\r\n\
         set-cookie: b=2\r\ncache-control: no-cache\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    let bodiless: [(Reply, &str); 2] = [
        (|| bare(StatusCode::NO_CONTENT, b""), "204 No Content"),
        (|| bare(StatusCode::NOT_MODIFIED, b""), "304 Not Modified"),
    ];
    for (reply, line) in bodiless {
        assert_eq!(
            built(reply)?,
            format!(
                "HTTP/1.1 {line}\r\nCache-Control: private, no-store\r\nConnection: close\r\n\r\n"
            )
        );
    }
    let refused: [(&str, Reply); 7] = [
        ("length", || with("content-length", "0")),
        ("encoding", || with("transfer-encoding", "chunked")),
        ("connection", || with("connection", "keep-alive")),
        ("upgrade", || with("upgrade", "h2c")),
        ("interim", || bare(StatusCode::EARLY_HINTS, b"")),
        ("204 body", || bare(StatusCode::NO_CONTENT, b"x")),
        ("304 body", || bare(StatusCode::NOT_MODIFIED, b"x")),
    ];
    for (what, reply) in refused {
        let out = built(reply)?;
        assert!(out.starts_with("HTTP/1.1 500 "), "{what}: {out}");
        assert_eq!(out.matches("HTTP/1.1").count(), 1, "{what}");
    }
    let refusal = built(|| Err(Error::Unauthorized))?;
    assert!(refusal.starts_with("HTTP/1.1 401 ") && refusal.contains("Connection: close"));
    Ok(())
}

#[test]
fn one_path_has_one_kind_of_route_and_one_handler_for_each_method() -> Test {
    type Mount = fn(&mut WorthHttpRouter<Bank>, &'static str, &World) -> Result<(), Error>;
    fn hook(
        routes: &mut WorthHttpRouter<Bank>,
        method: Method,
        path: &'static str,
    ) -> Result<(), Error> {
        routes.protocol_route(method, path, CAP, |_, body, _| Ok(Response::new(body)))
    }
    let query: Mount = |r, p, _| r.query::<Board>(p);
    let grouped: Mount = |r, p, _| {
        r.grouped::<Board, _>(p, Pace::immediate(), |live| {
            live.grouped(Account::REGION, Account::BALANCE)
        })
    };
    let action: Mount = |r, p, _| r.action::<Deposit>(p);
    let blob: Mount = |r, p, w| {
        let target = BlobTarget::Fixed(MAIN, w.account);
        r.blob::<Update, _, _, _>(p, target, Account::FILE, [4; 32])
    };
    let get: Mount = |r, p, _| hook(r, Method::GET, p);
    let post: Mount = |r, p, _| hook(r, Method::POST, p);
    let w = open()?;
    let mounts = [
        ("query", query),
        ("grouped", grouped),
        ("action", action),
        ("blob", blob),
        ("get", get),
        ("post", post),
    ];
    for (held, first) in mounts {
        for (new, second) in mounts {
            let shares = matches!(
                (held, new),
                ("query" | "grouped", "action")
                    | ("action", "query" | "grouped")
                    | ("get", "post")
                    | ("post", "get")
            );
            let mut routes = WorthHttpRouter::new();
            first(&mut routes, "/one", &w)?;
            let outcome = second(&mut routes, "/one", &w);
            assert_eq!(outcome.is_ok(), shares, "{held} then {new}");
            second(&mut routes, "/two", &w)?;
        }
        let mut routes = WorthHttpRouter::new();
        for path in ["one", "/one?x", "/one#x", ""] {
            let refused = first(&mut routes, path, &w);
            assert!(
                matches!(refused, Err(Error::Configuration)),
                "{held} {path}"
            );
        }
        // Only the socket's own routes may share the upgrade path.
        let at_socket = first(&mut routes, "/ws", &w).is_ok();
        let json = matches!(held, "query" | "grouped" | "action");
        assert_eq!(at_socket, json, "{held} at /ws");
    }
    let mut routes = WorthHttpRouter::new();
    for method in [
        Method::HEAD,
        Method::OPTIONS,
        Method::CONNECT,
        Method::TRACE,
    ] {
        assert!(matches!(
            hook(&mut routes, method, "/hook"),
            Err(Error::Configuration)
        ));
    }
    routes.mount_dev_client_feed(ClientTarget::OpenApi)?;
    assert!(hook(&mut routes, Method::POST, "/late").is_err());
    Ok(())
}

#[test]
fn a_feed_cannot_take_a_mounted_path_and_leaves_the_router_open() -> Test {
    let mut routes = WorthHttpRouter::<Bank>::new();
    let path = "/_devtools/client-contract/typescript/file";
    routes.protocol_route(Method::GET, path, CAP, |_, body, _| Ok(Response::new(body)))?;
    let refused = routes.mount_dev_client_feed(ClientTarget::TypeScript);
    assert!(matches!(refused, Err(Error::Configuration)));
    routes.protocol_route(Method::GET, "/hook", CAP, |_, body, _| {
        Ok(Response::new(body))
    })?;
    routes.mount_dev_client_feed(ClientTarget::OpenApi)?;
    Ok(())
}

#[test]
fn the_client_contract_does_not_describe_protocol_routes() -> Test {
    let digest = |hook: bool| -> Test<[u8; 32]> {
        let mut routes = WorthHttpRouter::<Bank>::new();
        if hook {
            routes.protocol_route(Method::POST, "/hook", CAP, |_, b, _| Ok(Response::new(b)))?;
        }
        let contract = routes.client_contract()?;
        let bundle = contract.plan(ClientTarget::OpenApi)?;
        assert!(bundle.files().values().all(|file| !file.contains("/hook")));
        Ok(contract.contract_digest())
    };
    assert_eq!(digest(true)?, digest(false)?);
    Ok(())
}
