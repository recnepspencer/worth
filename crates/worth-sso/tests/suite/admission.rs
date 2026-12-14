//! Access tokens at a real front door: HTTP requests and `/ws` streams over
//! the byte pipe, on a clock the test moves.
use super::fixture::*;
use bank_program::{Account, Bank, Board, Customer, EntityRef, Update};
use http::{header::AUTHORIZATION, HeaderMap, HeaderValue};
use std::{sync::Arc, time::Duration};
use worth_http::{
    ConnectionId, DescribableCodec, HttpAuthenticator, HttpLimits, JsonPage, QueryCodec, Reactor,
    WorthBin, WorthFrame, WorthHttpRouter, WorthHttpServer,
};
use worth_query_host::{
    Ability, CursorKey, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, Pace,
    PrincipalId, PurposeId, RamDisk, RamMedia, Rights, Run, ScopeKey, Timestamp, MAIN,
};
use worth_sso::*;

const SCOPE: ScopeKey = ScopeKey::new(0);
const TICK: Duration = Duration::from_micros(1);
/// From [`NOW`] to [`EXPIRY`].
const LIFETIME: Duration = Duration::from_secs(5);
/// The `Revoked` frame, then the close that follows it.
const REVOKED: [u8; 8] = [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3];
const PHONE: u8 = 1;
const LAPTOP: u8 = 2;

struct Page;
impl DescribableCodec<Board> for Page {
    fn query() -> Board {
        Board
    }
}
impl QueryCodec<Board> for Page {
    const PAGE: Option<JsonPage<Board>> = Some(JsonPage::of::<Self>());
}

struct World {
    server: WorthHttpServer<Bank>,
    home: Home<Bank>,
    clock: Arc<ManualClock>,
    clerk: PrincipalId,
    account: EntityRef<Account>,
    ring: HybridKeyRing,
    revocations: RevocationView,
}

impl World {
    fn open() -> Test<Self> {
        let clock = Arc::new(ManualClock::new(NOW));
        let config = HomeConfig::new(
            HomeId::from_bytes([9; 16]),
            clock.clone(),
            CursorKey::new([3; 32]),
        );
        let (home, _) = Home::<Bank>::open(RamMedia::new(&RamDisk::new()), config)?;
        let g = home.governance();
        let clerk = g.register_principal(b"clerk")?;
        g.grant(&Grant::allow(
            g.grant_id(b"enter"),
            clerk,
            Rights::of(&[Ability::Enter, Ability::Commit]),
            GrantTarget::Branch(MAIN),
        ))?;
        g.grant(&Grant::allow(
            g.grant_id(b"view"),
            clerk,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        ))?;
        let account = home
            .session(clerk)?
            .act::<Update, _>(Run::Fresh, clerk, None, |d| {
                d.in_scope(SCOPE);
                let owner = d.insert(Customer { number: 1 })?;
                d.insert(Account {
                    owner,
                    region: 4,
                    balance: 50,
                    note: 9,
                    tax: 42,
                })
            })?
            .executed()?
            .0;
        let mut routes = WorthHttpRouter::<Bank>::new();
        routes.paced_query::<Board, Page>("/board", Pace::immediate())?;
        let ring = HybridKeyRing::new(signing_key()?);
        let revocations = RevocationView::default();
        let credentials = SsoAuthenticator::new(
            ring.verifier(TokenPolicy::HybridPqOnly),
            revocations.clone(),
        );
        let limits = HttpLimits::default();
        Ok(Self {
            server: WorthHttpServer::new(home.clone(), routes, credentials, limits)?,
            home,
            clock,
            clerk,
            account,
            ring,
            revocations,
        })
    }

    fn set_balance(&self, balance: i64) -> Test {
        self.home
            .session(self.clerk)?
            .act::<Update, _>(Run::Fresh, self.clerk, None, |d| {
                d.set(self.account, Account::BALANCE, balance)
            })?
            .executed()?;
        Ok(())
    }

    fn login(&self, session: u8) -> Test<String> {
        issue(&self.ring, &claims(b"clerk", session))
    }
}

fn get(path: &str, token: &str, headers: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\n{headers}\r\n")
        .into_bytes()
}

fn step(r: &mut Reactor<'_, Bank>, id: ConnectionId, input: &[u8]) -> Test<(bool, Vec<u8>)> {
    let mut out = Vec::new();
    let closed = r.step(id, input, &mut out)?.closed;
    Ok((closed, out))
}

/// The status line's code for one request on its own connection.
fn status(r: &mut Reactor<'_, Bank>, token: &str) -> Test<String> {
    let id = r.connect(None)?;
    let (_, out) = step(r, id, &get("/board", token, ""))?;
    r.disconnect(id);
    let line = String::from_utf8(out)?;
    Ok(line.split(' ').nth(1).ok_or("no status")?.to_owned())
}

fn upgrade(token: &str) -> Vec<u8> {
    get("/ws", token, "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n")
}

fn subscribe(r: &mut Reactor<'_, Bank>, token: &str) -> Test<ConnectionId> {
    let id = r.connect(None)?;
    let (_, accepted) = step(r, id, &upgrade(token))?;
    assert!(accepted.starts_with(b"HTTP/1.1 101 "));
    let body = WorthBin::encode(&WorthFrame::Subscribe {
        path: "/board".into(),
        params: Default::default(),
    })?;
    // A zero mask leaves the payload as it is.
    let mut frame = vec![0x82, 0x80 | u8::try_from(body.len())?, 0, 0, 0, 0];
    frame.extend(body);
    let (closed, reset) = step(r, id, &frame)?;
    assert!(!closed && !reset.is_empty());
    Ok(id)
}

#[test]
fn a_token_serves_requests_and_its_stream_until_the_tick_before_it_expires() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let token = w.login(PHONE)?;
    let stream = subscribe(&mut r, &token)?;
    w.clock.advance(LIFETIME.saturating_sub(TICK))?;
    w.set_balance(61)?;
    let (closed, delta) = step(&mut r, stream, &[])?;
    assert!(!closed && !delta.is_empty() && delta != REVOKED);
    assert_eq!(status(&mut r, &token)?, "200");
    assert_eq!(r.next_timeout()?, Some(TICK));

    // Nothing is queued, so the expiry alone ends the idle stream.
    w.clock.advance(TICK)?;
    assert_eq!(w.home.clock()?, EXPIRY);
    assert_eq!(step(&mut r, stream, &[])?, (true, REVOKED.to_vec()));
    assert_eq!(status(&mut r, &token)?, "401");
    let late = r.connect(None)?;
    let (_, refused) = step(&mut r, late, &upgrade(&token))?;
    assert!(refused.starts_with(b"HTTP/1.1 401 "));
    Ok(())
}

#[test]
fn ending_one_login_closes_its_stream_and_leaves_the_principal_signed_in() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let (phone, laptop) = (w.login(PHONE)?, w.login(LAPTOP)?);
    let ended = subscribe(&mut r, &phone)?;
    let kept = subscribe(&mut r, &laptop)?;
    w.revocations.revoke_session([PHONE; 16]);
    w.set_balance(61)?;
    assert_eq!(step(&mut r, ended, &[])?, (true, REVOKED.to_vec()));
    let (closed, delta) = step(&mut r, kept, &[])?;
    assert!(!closed && !delta.is_empty() && delta != REVOKED);
    assert_eq!(status(&mut r, &phone)?, "401");
    assert_eq!(status(&mut r, &laptop)?, "200");
    assert_eq!(status(&mut r, &w.login(3)?)?, "200");
    Ok(())
}

#[test]
fn a_retired_key_admits_no_new_request_while_its_successor_does() -> Test {
    let w = World::open()?;
    let mut r = w.server.reactor()?;
    let before = w.login(PHONE)?;
    let old = w.ring.rotate(signing_key()?)?;
    let after = w.login(PHONE)?;
    assert_eq!(status(&mut r, &before)?, "200");
    w.ring.retire(old)?;
    assert_eq!(status(&mut r, &before)?, "401");
    assert_eq!(status(&mut r, &after)?, "200");
    Ok(())
}

fn bearer(value: &str) -> Test<HeaderMap> {
    Ok(HeaderMap::from_iter([(
        AUTHORIZATION,
        HeaderValue::from_str(value)?,
    )]))
}

#[test]
fn an_admitted_caller_is_exactly_what_the_token_claims() -> Test {
    let ring = HybridKeyRing::new(signing_key()?);
    let credentials = SsoAuthenticator::new(
        ring.verifier(TokenPolicy::HybridPqOnly),
        RevocationView::default(),
    );
    let purpose = Some(PurposeId::new(7));
    let token = issue(
        &ring,
        &TokenClaims {
            purpose,
            ..claims(b"clerk", PHONE)
        },
    )?;
    let headers = bearer(&format!("bearer {token}"))?;
    let caller = credentials.authenticate(&headers, NOW).ok_or("refused")?;
    assert_eq!(&*caller.principal_key, b"clerk");
    assert_eq!(caller.purpose, purpose);
    assert_eq!(caller.session_id, Some([PHONE; 16]));
    assert_eq!(caller.expires_at, Some(EXPIRY));
    let last = Timestamp::from_unix_micros(EXPIRY.unix_micros() - 1);
    assert!(credentials.is_session_active(&caller, last));
    assert!(!credentials.is_session_active(&caller, EXPIRY));
    assert!(credentials.authenticate(&headers, last).is_some());
    assert_eq!(credentials.verify(&headers, EXPIRY), Err(Error::Expired));
    Ok(())
}

#[test]
fn the_reason_an_ended_login_is_refused_is_that_it_ended() -> Test {
    let ring = HybridKeyRing::new(signing_key()?);
    let revocations = RevocationView::default();
    let credentials = SsoAuthenticator::new(
        ring.verifier(TokenPolicy::HybridPqOnly),
        revocations.clone(),
    );
    let sign_in = |session| {
        bearer(&format!(
            "Bearer {}",
            issue(&ring, &claims(b"clerk", session))?
        ))
    };
    let (phone, laptop) = (sign_in(PHONE)?, sign_in(LAPTOP)?);
    revocations.revoke_session([PHONE; 16]);
    assert_eq!(credentials.verify(&phone, NOW), Err(Error::SessionRevoked));
    assert!(credentials.authenticate(&phone, NOW).is_none());
    assert!(credentials.verify(&laptop, NOW).is_ok());
    Ok(())
}

#[test]
fn anything_but_one_bearer_token_is_a_missing_credential() -> Test {
    let ring = HybridKeyRing::new(signing_key()?);
    let credentials = SsoAuthenticator::new(
        ring.verifier(TokenPolicy::HybridPqOnly),
        RevocationView::default(),
    );
    let token = issue(&ring, &claims(b"clerk", PHONE))?;
    let mut twice = bearer(&format!("Bearer {token}"))?;
    assert!(credentials.verify(&twice, NOW).is_ok());
    twice.append(AUTHORIZATION, HeaderValue::from_static("Bearer other"));
    for headers in [
        HeaderMap::new(),
        twice,
        bearer(&token)?,
        bearer(&format!("Basic {token}"))?,
        bearer(&format!("Bearer{token}"))?,
        bearer("Bearer")?,
    ] {
        assert_eq!(
            credentials.verify(&headers, NOW),
            Err(Error::MissingCredential)
        );
    }
    assert_eq!(
        credentials.verify(&bearer(&format!("Bearer {token} extra"))?, NOW),
        Err(Error::MalformedToken)
    );
    Ok(())
}
