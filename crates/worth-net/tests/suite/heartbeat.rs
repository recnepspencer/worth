mod authority;
mod continuity;
mod loopback;
mod malformed;
mod memory;
use super::keys::{caller, Keys, Test};
use std::{sync::Arc, time::Duration};
use worth_net::{
    ConnectionId, Error, ReportStatus, WorthFrame, WorthNetClient, WorthNetDaemon, WorthNetServer,
};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, RebacPolicy, Rights, ScopeKey,
    Timestamp, WorthAction, WorthEntity, WorthObservedChannel, WorthRelation,
};
use worth_query_host::{Grant, GrantTarget, Home, HomeId, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{ObservedValue, OpsDraftAdvancedExt, OpsSessionExt};

#[derive(Debug, PartialEq, WorthObservedChannel)]
#[worth(
    name = "cell.health",
    max_entries = 1,
    max_bytes = 16,
    stale_after_micros = 1_000_000
)]
struct Health(u32);

#[derive(WorthObservedChannel)]
#[worth(
    name = "cell.load",
    max_entries = 1024,
    max_bytes = 16,
    stale_after_micros = 1_000_000
)]
struct Load(u32);

#[derive(WorthEntity)]
#[worth(name = "cell.worker", principal)]
struct Worker {
    assigned: u32,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "cell.link", from = Worker, to = Worker)]
struct Link;

#[derive(WorthAction)]
#[worth(name = "cell.place", writes(Worker, Link))]
struct Place {}

worth_program! {
    struct Cell;
    name: "cell", entities: [Worker], relations: [Link], actions: [Place], observed: [Health, Load],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through(Link::RELATION.kind())),
}

type Server = WorthNetServer<Cell>;
type Client = WorthNetClient<Cell>;

struct World {
    home: Home<Cell>,
    clock: Arc<ManualClock>,
    worker: EntityId,
    planner: EntityId,
    server: Keys,
    client: Keys,
}

fn start() -> Timestamp {
    Timestamp::from_unix_micros(100)
}

impl World {
    fn new() -> Test<Self> {
        let clock = Arc::new(ManualClock::new(start()));
        let config = HomeConfig::new(
            HomeId::from_bytes([2; 16]),
            clock.clone(),
            CursorKey::new([3; 32]),
        );
        let (home, _) =
            worth_query_open::HomeBuilder::<Cell>::new(RamMedia::new(&RamDisk::new()), config)
                .open()?;
        let worker = home.govern(|tx| tx.set_principal(b"worker", true))?.0;
        let planner = home.govern(|tx| tx.set_principal(b"planner", true))?.0;
        let enter = GrantTarget::Branch(MAIN);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"worker"),
                worker,
                Rights::of(&[Ability::Enter]),
                enter,
            ))
        })?;
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"planner"),
                planner,
                Rights::of(&[Ability::Enter, Ability::Commit, Ability::Fork]),
                enter,
            ))
        })?;
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"write"),
                planner,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(ScopeKey::DEFAULT),
            ))
        })?;
        home.session(planner)?
            .act(Run::fresh(planner, Place {}), |d, _| {
                d.place_principal(worker, Worker { assigned: 0 })
            })?
            .executed()?;
        Ok(Self {
            home,
            clock,
            worker,
            planner,
            server: Keys::new()?,
            client: Keys::new()?,
        })
    }

    fn server(&self, key: &'static [u8]) -> Test<Server> {
        self.on_branch(key, MAIN)
    }

    fn on_branch(&self, key: &'static [u8], branch: worth_query_host::BranchId) -> Test<Server> {
        let mut s = Server::new(
            self.home.clone(),
            self.server.identity(&self.client)?,
            move |_| Some(caller(key)),
            [1; 32],
            512,
        )?;
        s.register_report::<Health>(branch)?;
        Ok(s)
    }

    fn client(&self, server: &Server) -> Test<Client> {
        let mut client = Client::new(
            self.client.identity(&self.server)?,
            "localhost".try_into()?,
            server.verifying_key(),
        )?;
        client.enroll::<Health>()?;
        Ok(client)
    }

    fn read(&self) -> Test<ObservedValue<Health>> {
        Ok(self.home.session(self.planner)?.observed(self.worker)?)
    }

    fn open(&self, s: &mut Server) -> Test<Stream> {
        Stream::open(s, self.client(s)?)
    }
}

struct Stream {
    id: ConnectionId,
    c: Client,
}
impl Stream {
    fn open(s: &mut Server, mut c: Client) -> Test<Self> {
        let id = s.connect()?;
        let mut reply = Vec::new();
        for _ in 0..6 {
            let mut request = Vec::new();
            let frames = c.step(&reply, &mut request, start())?;
            if matches!(frames.as_slice(), [WorthFrame::UpToDate { .. }]) {
                return Ok(Stream { id, c });
            }
            reply.clear();
            s.step(id, &request, Some(&mut reply))?;
        }
        Err("no signed admission".into())
    }
    fn request(&mut self, seq: u64, value: u32) -> Test<Vec<u8>> {
        self.c.report(seq, &Health(value))?;
        let mut request = Vec::new();
        self.c.step(&[], &mut request, start())?;
        Ok(request)
    }

    fn submit(&mut self, s: &mut Server, seq: u64, value: u32, status: ReportStatus) -> Test {
        let mut reply = Vec::new();
        for part in self.request(seq, value)?.chunks(13) {
            s.step(self.id, part, Some(&mut reply))?;
        }
        assert!(self.c.step(&reply, &mut Vec::new(), start())?.is_empty());
        assert_eq!(self.c.take_report_status(), Some((seq, status)));
        Ok(())
    }

    fn revoked(&mut self, s: &mut Server, request: &[u8]) -> Test {
        let mut reply = Vec::new();
        assert!(s.step(self.id, request, Some(&mut reply))?.closed);
        assert_eq!(
            self.c.step(&reply, &mut Vec::new(), start())?,
            [WorthFrame::Revoked]
        );
        assert_eq!(self.c.take_report_status(), None);
        Ok(())
    }
}

#[test]
fn equal_and_lower_sequences_cannot_refresh_or_change_the_observation() -> Test {
    let w = World::new()?;
    let mut s = w.server(b"worker")?;
    let mut stream = w.open(&mut s)?;
    assert!(matches!(
        stream.c.report(0, &Health(9)),
        Err(Error::Invalid)
    ));
    w.clock.advance(Duration::from_secs(1))?;
    stream.submit(&mut s, 4, 22, ReportStatus::Accepted)?;
    let observed_at = w.home.clock()?;
    w.clock.advance(Duration::from_millis(999))?;
    stream.submit(&mut s, 4, 22, ReportStatus::Duplicate)?;
    stream.submit(&mut s, 3, 100, ReportStatus::Superseded)?;
    assert_eq!(
        w.read()?,
        ObservedValue::Fresh {
            value: Health(22),
            observed_at
        }
    );
    w.clock.advance(Duration::from_millis(1))?;
    stream.submit(&mut s, 4, 22, ReportStatus::Duplicate)?;
    let stale = ObservedValue::Stale {
        expired_at: w.home.clock()?,
    };
    assert_eq!(w.read()?, stale);
    let mismatch = stream.request(4, 100)?;
    assert!(matches!(
        s.step(stream.id, &mismatch, None),
        Err(Error::Invalid)
    ));
    assert_eq!(w.read()?, stale);
    let mut next = w.open(&mut s)?;
    next.submit(&mut s, u64::MAX, 5, ReportStatus::Accepted)?;
    assert!(matches!(
        next.c.report(u64::MAX.wrapping_add(1), &Health(6)),
        Err(Error::Invalid)
    ));
    next.submit(&mut s, 1, 6, ReportStatus::Superseded)?;
    assert_eq!(
        w.read()?,
        ObservedValue::Fresh {
            value: Health(5),
            observed_at: w.home.clock()?
        }
    );
    Ok(())
}

#[test]
fn reconnect_fences_in_flight_bytes_and_preserves_the_floor_across_close() -> Test {
    let w = World::new()?;
    let mut s = w.server(b"worker")?;
    let mut old = w.open(&mut s)?;
    old.submit(&mut s, 10, 4, ReportStatus::Accepted)?;
    let delayed = old.request(100, 77)?;
    let mut replacement = w.server(b"worker")?;
    let mut active = w.open(&mut replacement)?;
    old.revoked(&mut s, &delayed)?;
    active.submit(&mut replacement, 10, 4, ReportStatus::Duplicate)?;
    active.submit(&mut replacement, 11, 8, ReportStatus::Accepted)?;
    replacement.disconnect(active.id);
    let mut current = w.open(&mut s)?;
    current.submit(&mut s, 1, 23, ReportStatus::Superseded)?;
    assert_eq!(
        w.read()?,
        ObservedValue::Fresh {
            value: Health(8),
            observed_at: start()
        }
    );
    Ok(())
}
