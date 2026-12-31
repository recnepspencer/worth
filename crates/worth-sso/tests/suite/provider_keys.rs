//! A provider's published keys: fetched once for every sign-in waiting on
//! them, while the reactor serves everyone else; looked for again for a
//! new key id only once a cooldown ends, and refreshed when they age out
//! on the home's clock, with no thread of their own.
use super::{
    enterprise_world::*,
    fixture::*,
    front_door::{status, step, streams, subscribe},
    mock_idp::*,
    sso_world::PATIENCE,
};
use bank_program::Bank;
use std::{thread, time::Duration};
use worth_http::{ConnectionId, Reactor};

/// Long enough for an idle worker to take up a queued request.
const QUIET: Duration = Duration::from_millis(200);

/// Discovery and JWK set requests the provider has had.
fn fetches(provider: &Provider) -> (usize, usize) {
    (
        provider.requests("/openid-configuration"),
        provider.requests("/jwks"),
    )
}

pub fn start(id: &str) -> Vec<u8> {
    format!("GET /auth/federation/start/{id} HTTP/1.1\r\nHost: app.example.com\r\n\r\n")
        .into_bytes()
}

/// Sends `request` on a new connection, which waits on a worker.
pub fn ask(r: &mut Reactor<'_, Bank>, request: &[u8]) -> Test<ConnectionId> {
    let id = r.connect(None)?;
    let (_, out) = step(r, id, request)?;
    assert!(out.is_empty(), "answered before its provider was");
    Ok(id)
}

/// Runs the reactor until every connection in `ids` has received its
/// response head, stepping all of them so an earlier finisher never
/// keeps the shared worker wake busy while another is still finishing.
pub fn replies(r: &mut Reactor<'_, Bank>, ids: &[ConnectionId]) -> Test<Vec<String>> {
    let mut slots: Vec<(ConnectionId, Vec<u8>, bool)> =
        ids.iter().map(|&id| (id, Vec::new(), false)).collect();
    for _ in 0..256 {
        let mut progressed = false;
        for (id, buf, done) in &mut slots {
            if *done {
                continue;
            }
            let before = buf.len();
            r.step(*id, &[], buf)?;
            if buf.len() > before {
                progressed = true;
            }
            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                *done = true;
            }
        }
        if slots.iter().all(|(_, _, done)| *done) {
            return slots
                .into_iter()
                .map(|(_, buf, _)| Ok(String::from_utf8(buf)?))
                .collect();
        }
        if !progressed {
            r.wait(Some(Duration::from_millis(50)))?;
        }
    }
    Err("the answer never came".into())
}

/// Runs the reactor until connection `id` is sent its response's head.
pub fn reply(r: &mut Reactor<'_, Bank>, id: ConnectionId) -> Test<String> {
    Ok(replies(r, &[id])?.pop().ok_or("the answer never came")?)
}

#[test]
fn sign_ins_waiting_on_a_providers_keys_share_one_fetch() -> Test {
    let w = Enterprise::open()?;
    let (began, release) = w.okta.hold();
    let mut r = w.server.reactor()?;
    let first = ask(&mut r, &start(OKTA))?;
    began.recv_timeout(PATIENCE)?;
    let waiting = [ask(&mut r, &start(OKTA))?, ask(&mut r, &start(OKTA))?];
    // A second fetch would reach the provider, held or not.
    thread::sleep(QUIET);
    assert_eq!(fetches(&w.okta), (1, 1));
    release.send(())?;
    for answer in replies(&mut r, &[first, waiting[0], waiting[1]])? {
        assert!(answer.starts_with("HTTP/1.1 302 "), "{answer}");
    }
    assert_eq!(fetches(&w.okta), (1, 1));
    assert_eq!(fetches(&w.entra), (0, 0));
    Ok(())
}

#[test]
fn a_providers_slow_keys_hold_up_no_other_request_or_stream() -> Test {
    let w = Enterprise::open()?;
    let idp = w.sso.identity();
    idp.register_subject(subject(1))?;
    let clerk = idp.issue_session(auth(subject(1)))?;
    let (began, release) = w.entra.hold();
    let mut r = w.server.reactor()?;
    let live = subscribe(&mut r, &clerk.access)?;
    let held = ask(&mut r, &start(ENTRA))?;
    began.recv_timeout(PATIENCE)?;
    for balance in 1..=5 {
        w.set_balance(balance)?;
        assert!(
            streams(&mut r, live)?,
            "the stream stalled behind the fetch"
        );
        assert_eq!(status(&mut r, &clerk.access)?, "200");
    }
    let (_, out) = step(&mut r, held, &[])?;
    assert!(out.is_empty(), "answered without the provider's keys");
    release.send(())?;
    let answer = reply(&mut r, held)?;
    assert!(answer.starts_with("HTTP/1.1 302 "), "{answer}");
    Ok(())
}

#[test]
fn a_new_key_id_is_sought_after_a_cooldown_and_keys_age_out_on_the_clock() -> Test {
    let w = Enterprise::open()?;
    let sign_in = |sub: &str| -> Test<u16> { Ok(w.federate(OKTA, sub, |_| {})?.status) };
    // Nothing is fetched before a sign-in needs it, however time moves.
    w.clock.advance(Duration::from_secs(7200))?;
    assert_eq!(fetches(&w.okta), (0, 0));
    assert_eq!(sign_in("a")?, 302);
    assert_eq!(fetches(&w.okta), (1, 1));
    w.okta.rotate(vec![SigningKey::es256("okta-2")?]);
    // Within a minute of the last fetch, an unknown key id fetches nothing,
    // so tokens naming forged ids cannot drive a fetch each.
    for n in 0..5 {
        assert_eq!(sign_in(&format!("b{n}"))?, 401);
    }
    w.clock.advance(Duration::from_secs(59))?;
    assert_eq!(sign_in("c")?, 401);
    assert_eq!(fetches(&w.okta), (1, 1));
    w.clock.advance(Duration::from_secs(1))?;
    assert_eq!(sign_in("d")?, 302);
    assert_eq!(fetches(&w.okta), (2, 2));
    // Fetched keys serve for an hour; the first sign-in after refreshes
    // them, and its own fetch serves it.
    w.clock.advance(Duration::from_secs(3599))?;
    assert_eq!(sign_in("e")?, 302);
    assert_eq!(fetches(&w.okta), (2, 2));
    w.clock.advance(Duration::from_secs(1))?;
    assert_eq!(sign_in("f")?, 302);
    assert_eq!(fetches(&w.okta), (3, 3));
    Ok(())
}

#[test]
fn a_fetch_whose_transport_panics_fails_alone_and_the_next_sign_in_fetches() -> Test {
    let w = Enterprise::open()?;
    w.okta.panic_next_fetch();
    let mut r = w.server.reactor()?;
    let first = ask(&mut r, &start(OKTA))?;
    let answer = reply(&mut r, first)?;
    assert!(!answer.starts_with("HTTP/1.1 302 "), "{answer}");
    // The panic failed its attempt like any failed fetch, so the retry is
    // due a backoff later and the sign-in then leads it; held by a leader
    // that is gone, it would wait out every look instead.
    w.clock.advance(Duration::from_secs(1))?;
    let next = ask(&mut r, &start(OKTA))?;
    let answer = reply(&mut r, next)?;
    assert!(answer.starts_with("HTTP/1.1 302 "), "{answer}");
    assert_eq!(fetches(&w.okta), (2, 2));
    Ok(())
}

#[test]
fn federation_cookie_tracks_the_transaction_window_in_whole_seconds() -> Test {
    use worth_query_host::TickSpan;
    use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
    use worth_sso::{Identity, SsoConfig, SsoLifetimePolicy};
    let clock = std::sync::Arc::new(ManualClock::new(NOW));
    let custody = std::sync::Arc::new(Custody::new()?).key_custody();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]));
    let (identity, _) =
        worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config)
            .provide(custody)
            .open()?;
    let policy = SsoLifetimePolicy {
        transaction: TickSpan::from_millis(1500).ok_or("window")?,
        ..Default::default()
    };
    let sso = SsoConfig::new(super::passkey_device::ORIGIN)?.lifetimes(policy);
    let w = Enterprise::with_identity(identity, clock, sso)?;
    let mut reactor = w.server.reactor()?;
    let id = ask(&mut reactor, &start(OKTA))?;
    let response = reply(&mut reactor, id)?;
    assert!(response
        .lines()
        .any(|line| line.contains("worth_sso_rp=") && line.ends_with("Max-Age=2")));
    Ok(())
}
