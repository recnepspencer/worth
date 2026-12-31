//! A bank home's HTTP front door admitting access tokens of an identity
//! home: requests and `/ws` streams over the byte pipe, on one clock the
//! test moves.
use super::fixture::*;
use bank_program::{Account, Bank, BankOp, Board, EntityRef, RatesHook, Update};
use std::time::Duration;
use worth_http::{
    ConnectionId, DescribableCodec, HttpLimits, JsonPage, QueryCodec, Reactor, WorthBin,
    WorthFrame, WorthHttpRouter, WorthHttpServer,
};
use worth_query_decl::BoundedVec;
use worth_query_decl::{Ability, EntityId, Rights, ScopeKey};
use worth_query_host::{Grant, GrantTarget, Home, HomeId, Pace, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_sso::*;

const SCOPE: ScopeKey = ScopeKey::DEFAULT;
pub const TICK: Duration = Duration::from_micros(1);
/// The `Revoked` frame, then the close that follows it.
pub const REVOKED: [u8; 8] = [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3];
/// The clerk, and a teller the clerk's sign-outs must leave alone.
pub const CLERK: u8 = 1;
pub const TELLER: u8 = 2;

struct Page;
impl DescribableCodec<Board> for Page {
    fn query() -> Board {
        Board
    }
}
impl QueryCodec<Board> for Page {
    const PAGE: Option<JsonPage<Board>> = Some(JsonPage::of::<Self>());
}

pub struct World {
    pub server: WorthHttpServer<Bank>,
    pub idp: Idp,
    home: Home<Bank>,
    clerk: EntityId,
    account: EntityRef<Account>,
}

/// Registers the principal `key` in the bank home, able to read and
/// write its rows; `n` names its grants.
fn member(home: &Home<Bank>, key: &[u8], n: u8) -> Test<EntityId> {
    let who = home.govern(|tx| tx.set_principal(key, true))?.0;
    for (label, rights, target) in [
        (
            b"enter",
            [Ability::Enter, Ability::Commit],
            GrantTarget::Branch(MAIN),
        ),
        (
            b"rows_",
            [Ability::Read, Ability::Write],
            GrantTarget::Scope(SCOPE),
        ),
    ] {
        let id = worth_query_host::grant_named(&[&label[..], &[n]].concat());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, Rights::of(&rights), target)))?;
    }
    Ok(who)
}

impl World {
    pub fn open() -> Test<Self> {
        Self::admitting(|idp| Ok(idp.idp.authenticator(TokenPolicy::HybridPqOnly, AUDIENCE)))
    }

    /// A bank home whose front door admits by `credentials`.
    pub fn admitting(credentials: impl FnOnce(&Idp) -> Test<SsoAuthenticator>) -> Test<Self> {
        let idp = Idp::new()?;
        let config = HomeConfig::new(
            HomeId::from_bytes([8; 16]),
            idp.clock.clone(),
            CursorKey::new([3; 32]),
        );
        let (home, _) =
            worth_query_open::HomeBuilder::<Bank>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(RatesHook::default())
                .open()?;
        let clerk = member(&home, &subject(CLERK).principal_key(), CLERK)?;
        member(&home, &subject(TELLER).principal_key(), TELLER)?;
        let session = home.session(clerk)?;
        let owner = EntityRef::new(
            session
                .act(Run::fresh(Update {
                    scope: None,
                    ops: BoundedVec::new(vec![BankOp::InsertCustomer { number: 1 }])?,
                }))?
                .executed()?
                .0
                .into_iter()
                .next()
                .ok_or("missing customer")?,
        )?;
        let account = EntityRef::new(
            session
                .act(Run::fresh(Update {
                    scope: None,
                    ops: BoundedVec::new(vec![BankOp::InsertAccount {
                        owner,
                        region: 4,
                        balance: 50,
                        note: 9,
                        tax: 42,
                    }])?,
                }))?
                .executed()?
                .0
                .into_iter()
                .next()
                .ok_or("missing account")?,
        )?;
        let mut routes = WorthHttpRouter::<Bank>::new();
        routes.paced_query::<Board, Page>("/board", Pace::immediate())?;
        let credentials = credentials(&idp)?;
        let limits = HttpLimits::default();
        Ok(Self {
            server: WorthHttpServer::new(home.clone(), routes, credentials, limits)?,
            idp,
            home,
            clerk,
            account,
        })
    }

    /// A change every open stream of the board is sent.
    pub fn set_balance(&self, balance: i64) -> Test {
        self.home
            .session(self.clerk)?
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![BankOp::SetBalance {
                    account: self.account,
                    balance,
                }])?,
            }))?
            .executed()?;
        Ok(())
    }

    /// Admits the principal `key` to the bank home's rows; `n` names its
    /// grants.
    pub fn admit(&self, key: &[u8], n: u8) -> Test {
        member(&self.home, key, n).map(drop)
    }

    /// Registers subject `n` with the identity home and signs it in.
    pub fn login(&self, n: u8) -> Test<IssuedSession> {
        self.idp.sign_in(n)
    }
}

fn get(path: &str, token: &str, headers: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\n{headers}\r\n")
        .into_bytes()
}

pub fn step(r: &mut Reactor<'_, Bank>, id: ConnectionId, input: &[u8]) -> Test<(bool, Vec<u8>)> {
    let mut out = Vec::new();
    let closed = r.step(id, input, &mut out)?.closed;
    Ok((closed, out))
}

/// The status line's code for one request on its own connection.
pub fn status(r: &mut Reactor<'_, Bank>, token: &str) -> Test<String> {
    let id = r.connect(None)?;
    let (_, out) = step(r, id, &get("/board", token, ""))?;
    r.disconnect(id);
    let line = String::from_utf8(out)?;
    Ok(line.split(' ').nth(1).ok_or("no status")?.to_owned())
}

pub fn upgrade(token: &str) -> Vec<u8> {
    get("/ws", token, "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n")
}

pub fn subscribe(r: &mut Reactor<'_, Bank>, token: &str) -> Test<ConnectionId> {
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

/// Whether the stream still receives the board's changes, or was told
/// its session ended and closed.
pub fn streams(r: &mut Reactor<'_, Bank>, id: ConnectionId) -> Test<bool> {
    let (closed, out) = step(r, id, &[])?;
    if (closed, out.as_slice()) == (true, &REVOKED[..]) {
        return Ok(false);
    }
    assert!(
        !closed && !out.is_empty(),
        "the stream neither moved nor ended"
    );
    Ok(true)
}
