pub use super::keys::{caller, Keys, Test};
use bank_program::{Account, Bank, BankOp, Board, EntityRef, RatesHook, Update};
use std::sync::Arc;
use worth_net::*;
use worth_query_decl::{Ability, BoundedVec, EntityId, Rights, ScopeKey, Timestamp};
use worth_query_host::{Grant, GrantTarget, Home, HomeId, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

pub type Server = WorthNetServer<Bank>;
pub type Client = WorthNetClient<Bank>;
pub const SCOPE: ScopeKey = ScopeKey::DEFAULT;

pub struct World {
    pub home: Home<Bank>,
    pub clock: Arc<ManualClock>,
    pub reader: EntityId,
    pub author: EntityId,
    pub row: EntityRef<Account>,
}
impl World {
    pub fn new() -> Test<Self> {
        Self::with_hook(RatesHook::default())
    }
    pub fn with_hook(hook: RatesHook) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
        let config = HomeConfig::new(
            HomeId::from_bytes([1; 16]),
            clock.clone(),
            CursorKey::new([2; 32]),
        );
        let (home, _) =
            worth_query_open::HomeBuilder::<Bank>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(hook)
                .bind_schedule::<bank_program::RunRates>()
                .open()?;
        let reader = home.govern(|tx| tx.set_principal(b"reader", true))?.0;
        let author = home.govern(|tx| tx.set_principal(b"author", true))?.0;
        for (who, branch, scope) in [(reader, b"enter", b"view"), (author, b"write", b"edit")] {
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(branch),
                    who,
                    Rights::of(&[Ability::Enter, Ability::Commit]),
                    GrantTarget::Branch(MAIN),
                ))
            })?;
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(scope),
                    who,
                    Rights::of(&[Ability::Read, Ability::Write]),
                    GrantTarget::Scope(SCOPE),
                ))
            })?;
        }
        let row = insert(&home, author, 50)?;
        Ok(Self {
            home,
            clock,
            reader,
            author,
            row,
        })
    }
    pub fn server(&self, server: &Keys, client: &Keys, key: &'static [u8]) -> Test<Server> {
        let allowed = client.cert.clone();
        let mut s = Server::new(
            self.home.clone(),
            server.identity(client)?,
            move |cert| (cert == allowed.as_ref()).then(|| caller(key)),
            [11; 32],
            1024,
        )?;
        s.register::<Board>(|params| params.is_empty().then_some(Board))?;
        Ok(s)
    }
    pub fn balance(&self, n: i64) -> Test {
        self.home
            .session(self.author)?
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![BankOp::SetBalance {
                    account: self.row,
                    balance: n,
                }])?,
            }))?
            .executed()?;
        Ok(())
    }
    pub fn hidden(&self) -> Test {
        self.home
            .session(self.author)?
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![
                    BankOp::SetTax {
                        account: self.row,
                        tax: 9988,
                    },
                    BankOp::SetNote {
                        account: self.row,
                        note: 99,
                    },
                ])?,
            }))?
            .executed()?;
        Ok(())
    }
    pub fn remove(&self, row: EntityRef<Account>) -> Test {
        self.home
            .session(self.author)?
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![BankOp::DeleteAccount { account: row }])?,
            }))?
            .executed()?;
        Ok(())
    }
}
pub fn insert(home: &Home<Bank>, author: EntityId, n: i64) -> Test<EntityRef<Account>> {
    let session = home.session(author)?;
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
    Ok(EntityRef::new(
        session
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![BankOp::InsertAccount {
                    owner,
                    region: 4,
                    balance: n,
                    note: 9,
                    tax: 42,
                }])?,
            }))?
            .executed()?
            .0
            .into_iter()
            .next()
            .ok_or("missing account")?,
    )?)
}
pub fn now() -> Timestamp {
    Timestamp::from_unix_micros(100)
}

pub fn open(
    s: &mut Server,
    server: &Keys,
    client: &Keys,
    cursor: Option<String>,
) -> Test<(ConnectionId, Client, WorthFrame)> {
    let mut c = Client::new(
        client.identity(server)?,
        "localhost".try_into()?,
        s.verifying_key(),
    )?;
    c.subscribe(ProjectionStream::<Board>::new(Vec::new()), cursor)?;
    handshake(s, c)
}
pub fn handshake(s: &mut Server, mut c: Client) -> Test<(ConnectionId, Client, WorthFrame)> {
    let id = s.connect()?;
    let mut response = Vec::new();
    for _ in 0..10 {
        let mut request = Vec::new();
        let frames = c.step(&response, &mut request, now())?;
        if let [first] = frames.as_slice() {
            return Ok((id, c, first.clone()));
        }
        response.clear();
        for chunk in request.chunks(283) {
            let p = s.step(id, chunk, Some(&mut response))?;
            assert_eq!(p.consumed, chunk.len());
        }
    }
    Err("no initial projection".into())
}
pub fn send(c: &mut Client, s: &mut Server, id: ConnectionId) -> Test<Progress> {
    let mut request = Vec::new();
    assert!(c.step(&[], &mut request, now())?.is_empty());
    Ok(s.step(id, &request, None)?)
}
pub fn read(c: &mut Client, s: &mut Server, id: ConnectionId) -> Test<WorthFrame> {
    let mut response = Vec::new();
    s.step(id, &[], Some(&mut response))?;
    let frames = c.step(&response, &mut Vec::new(), now())?;
    let [frame] = frames.as_slice() else {
        return Err("expected one frame".into());
    };
    Ok(frame.clone())
}
