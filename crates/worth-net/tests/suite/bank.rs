pub use super::keys::{Keys, Test};
use bank_program::{Account, Bank, Board, Customer, EntityRef, Update};
use std::sync::Arc;
use worth_net::*;
use worth_query_host::{
    Ability, CursorKey, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, PrincipalId,
    RamDisk, RamMedia, Rights, Run, ScopeKey, Timestamp, MAIN,
};

pub type Server = WorthNetServer<Bank>;
pub type Client = WorthNetClient<Bank>;
pub const SCOPE: ScopeKey = ScopeKey::new(0);

pub struct World {
    pub disk: RamDisk,
    pub home: Home<Bank>,
    pub clock: Arc<ManualClock>,
    pub reader: PrincipalId,
    pub author: PrincipalId,
    pub row: EntityRef<Account>,
}
impl World {
    pub fn new() -> Test<Self> {
        Self::with_handler(|_| Ok(()))
    }
    pub fn with_handler(
        handler: impl Fn(
                &mut worth_query_host::Draft<'_, Bank, Update>,
            ) -> Result<(), worth_query_host::Error>
            + Send
            + Sync
            + 'static,
    ) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
        let config = HomeConfig::new(
            HomeId::from_bytes([1; 16]),
            clock.clone(),
            CursorKey::new([2; 32]),
        );
        let disk = RamDisk::new();
        let (home, _) = Home::<Bank>::builder(RamMedia::new(&disk), config)
            .on_schedule::<Update>(move |draft, _| handler(draft))
            .open()?;
        let g = home.governance();
        let reader = g.register_principal(b"reader")?;
        let author = g.register_principal(b"author")?;
        for (who, branch, scope) in [(reader, b"enter", b"view"), (author, b"write", b"edit")] {
            g.grant(&Grant::allow(
                g.grant_id(branch),
                who,
                Rights::of(&[Ability::Enter, Ability::Commit]),
                GrantTarget::Branch(MAIN),
            ))?;
            g.grant(&Grant::allow(
                g.grant_id(scope),
                who,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(SCOPE),
            ))?;
        }
        let row = insert(&home, author, 50)?;
        Ok(Self {
            disk,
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
            move |cert| (cert == allowed.as_ref()).then(|| key.to_vec()),
            [11; 32],
            1024,
        )?;
        s.register::<Board>(|params| params.is_empty().then_some(Board))?;
        Ok(s)
    }
    pub fn balance(&self, n: i64) -> Test {
        self.home
            .session(self.author)?
            .act::<Update, _>(Run::Fresh, self.author, None, |d| {
                d.set(self.row, Account::BALANCE, n)
            })?
            .executed()?;
        Ok(())
    }
    pub fn hidden(&self) -> Test {
        self.home
            .session(self.author)?
            .act::<Update, _>(Run::Fresh, self.author, None, |d| {
                d.set(self.row, Account::TAX, 9988)?;
                d.set(self.row, Account::NOTE, 99)
            })?
            .executed()?;
        Ok(())
    }
    pub fn remove(&self, row: EntityRef<Account>) -> Test {
        self.home
            .session(self.author)?
            .act::<Update, _>(Run::Fresh, self.author, None, |d| d.delete(row))?
            .executed()?;
        Ok(())
    }
}
pub fn insert(home: &Home<Bank>, author: PrincipalId, n: i64) -> Test<EntityRef<Account>> {
    Ok(home
        .session(author)?
        .act::<Update, _>(Run::Fresh, author, None, |d| {
            d.in_scope(SCOPE);
            let owner = d.insert(Customer { number: 1 })?;
            d.insert(Account {
                owner,
                region: 4,
                balance: n,
                note: 9,
                tax: 42,
            })
        })?
        .executed()?
        .0)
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
