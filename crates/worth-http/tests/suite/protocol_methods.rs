//! Protocol routes serve every method a SCIM-style API needs, and one
//! trailing wildcard segment, while session routes stay GET and POST only.
use super::bank::*;
use bytes::Bytes;
use http::{Method, Response};
use std::sync::{Arc, Mutex};
use worth_http::*;

type Log = Arc<Mutex<Vec<(Method, String, Bytes)>>>;

/// A handler that records what it is given and answers with `tag`.
fn mount(
    routes: &mut WorthHttpRouter<Bank>,
    log: &Log,
    method: Method,
    path: &'static str,
    tag: &str,
) -> Test {
    let log = log.clone();
    let tag = Bytes::copy_from_slice(tag.as_bytes());
    routes.protocol_route(method, path, 64, move |head, body, _| {
        let seen = (head.method.clone(), head.uri.to_string(), body);
        log.lock().map_err(|_| Error::Transport)?.push(seen);
        Ok(Response::new(tag.clone()))
    })?;
    Ok(())
}

fn served(routes: WorthHttpRouter<Bank>) -> Test<World> {
    let mut w = open()?;
    w.server = WorthHttpServer::new(w.home.clone(), routes, Auth, HttpLimits::default())?;
    Ok(w)
}

/// The status and body of one exchange on a fresh connection.
fn exchange(w: &World, message: &[u8]) -> Test<(u16, Vec<u8>)> {
    let mut r = w.server.reactor()?;
    let id = r.connect(None)?;
    let mut out = Vec::new();
    r.step(id, message, &mut out)?;
    r.disconnect(id);
    let code = std::str::from_utf8(out.get(9..12).ok_or("no status line")?)?.parse()?;
    let at = out
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("no head end")?;
    Ok((code, out.split_off(at + 4)))
}

fn taken(log: &Log) -> Test<Vec<(Method, String, Bytes)>> {
    Ok(std::mem::take(&mut *log.lock().map_err(|_| "log")?))
}

#[test]
fn put_patch_and_delete_reach_their_own_handlers_and_only_put_and_patch_carry_bodies() -> Test {
    let log = Log::default();
    let mut routes = WorthHttpRouter::new();
    for method in [
        Method::GET,
        Method::POST,
        Method::PUT,
        Method::PATCH,
        Method::DELETE,
    ] {
        mount(
            &mut routes,
            &log,
            method.clone(),
            "/scim/v2/Users",
            method.as_str(),
        )?;
    }
    let w = served(routes)?;
    for (method, body) in [
        ("PUT", "{\"a\":1}"),
        ("PATCH", "[]"),
        ("DELETE", ""),
        ("POST", "x"),
    ] {
        let (code, reply) = exchange(&w, &request(method, "/scim/v2/Users", "", body))?;
        assert_eq!((code, reply.as_slice()), (200, method.as_bytes()));
        let seen = taken(&log)?;
        assert_eq!(seen.len(), 1);
        let (got, target, bytes) = seen.first().ok_or("no call")?;
        assert_eq!(
            (got.as_str(), target.as_str(), &bytes[..]),
            (method, "/scim/v2/Users", body.as_bytes())
        );
    }
    // A chunked PUT body arrives whole, exactly as a fixed one does.
    let chunked = "PUT /scim/v2/Users HTTP/1.1\r\nHost: bank\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n";
    assert_eq!(exchange(&w, chunked.as_bytes())?.0, 200);
    assert_eq!(
        taken(&log)?.first().map(|(_, _, b)| b.clone()),
        Some(Bytes::from_static(b"abc"))
    );
    // GET and DELETE carry no body, by length or by chunks.
    for method in ["GET", "DELETE"] {
        assert_eq!(
            exchange(&w, &request(method, "/scim/v2/Users", "", "x"))?.0,
            400
        );
        let chunked = format!("{method} /scim/v2/Users HTTP/1.1\r\nHost: bank\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n");
        assert_eq!(exchange(&w, chunked.as_bytes())?.0, 400);
    }
    assert!(taken(&log)?.is_empty());
    Ok(())
}

#[test]
fn session_routes_refuse_put_patch_and_delete_before_any_handler() -> Test {
    let w = open()?;
    for method in ["PUT", "PATCH", "DELETE"] {
        assert_eq!(
            exchange(&w, &request(method, "/board", "", ""))?.0,
            400,
            "{method}"
        );
    }
    assert_eq!(exchange(&w, &request("GET", "/board", "", ""))?.0, 200);
    Ok(())
}

#[test]
fn a_trailing_wildcard_matches_exactly_one_nonempty_segment_and_an_exact_path_wins() -> Test {
    let log = Log::default();
    let mut routes = WorthHttpRouter::new();
    mount(
        &mut routes,
        &log,
        Method::GET,
        "/scim/v2/Users/*",
        "one user",
    )?;
    mount(
        &mut routes,
        &log,
        Method::DELETE,
        "/scim/v2/Users/*",
        "deleted",
    )?;
    mount(&mut routes, &log, Method::GET, "/scim/v2/Users/me", "me")?;
    let w = served(routes)?;
    for (method, target, reply) in [
        ("GET", "/scim/v2/Users/2819c223", "one user"),
        (
            "GET",
            "/scim/v2/Users/2819c223?attributes=userName",
            "one user",
        ),
        ("GET", "/scim/v2/Users/*", "one user"),
        ("DELETE", "/scim/v2/Users/2819c223", "deleted"),
        ("GET", "/scim/v2/Users/me", "me"),
    ] {
        let answer = exchange(&w, &request(method, target, "", ""))?;
        assert_eq!(
            (answer.0, answer.1.as_slice()),
            (200, reply.as_bytes()),
            "{method} {target}"
        );
        let seen = taken(&log)?;
        assert_eq!(
            seen.first().map(|(_, t, _)| t.as_str()),
            Some(target),
            "the handler reads the target unchanged"
        );
    }
    // The exact route has no DELETE, and the wildcard does not stand in for it.
    assert_eq!(
        exchange(&w, &request("DELETE", "/scim/v2/Users/me", "", ""))?.0,
        404
    );
    for target in [
        "/scim/v2/Users/",
        "/scim/v2/Users/a/b",
        "/scim/v2/Users",
        "/scim/v2/Groups/a",
    ] {
        // Not a protocol route, so the verified caller meets an unknown path.
        assert_eq!(
            exchange(&w, &request("GET", target, "", ""))?.0,
            404,
            "{target}"
        );
    }
    assert_eq!(
        exchange(&w, &request("PUT", "/scim/v2/Users/2819c223", "", ""))?.0,
        404
    );
    assert!(taken(&log)?.is_empty());
    Ok(())
}

#[test]
fn a_wildcard_not_in_the_last_segment_or_on_a_session_route_is_a_configuration_error() -> Test {
    let log = Log::default();
    let mut routes = WorthHttpRouter::<Bank>::new();
    for path in [
        "/scim/*/Users",
        "/scim/*/*",
        "/scim/Users*",
        "/scim/v2/Users/*x",
        "/*/Users",
        "/*",
        "/a/**",
    ] {
        let refused = mount(&mut routes, &log, Method::GET, path, "");
        let refused = refused.err().and_then(|e| e.downcast::<Error>().ok());
        assert!(
            matches!(refused.as_deref(), Some(Error::Configuration)),
            "{path}"
        );
    }
    assert!(matches!(
        routes.query::<Board, Json>("/board/*"),
        Err(Error::Configuration)
    ));
    mount(&mut routes, &log, Method::GET, "/scim/v2/Users/*", "")?;
    mount(&mut routes, &log, Method::PATCH, "/scim/v2/Users/*", "")?;
    let twice = mount(&mut routes, &log, Method::PATCH, "/scim/v2/Users/*", "");
    assert!(twice.is_err());
    Ok(())
}
