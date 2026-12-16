//! Reset an authenticated route while it is reading an original WAL frame.
use crate::suite::fixture::{clock, entrant, grant, HOME};
use std::sync::{
    mpsc::{sync_channel, Receiver, SyncSender},
    Mutex,
};
use std::time::Duration;
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAbilities, WorthSchema,
};
use worth_query_host::{CursorKey, Home, HomeConfig, RamDisk, RamMedia, ReplicaSite};
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, SyncStrength, WriterLease,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "reset.operations")]
#[repr(u8)]
pub enum Operations {
    Replicate = 1,
}

#[derive(WorthSchema)]
#[worth(entity = "reset.item")]
pub struct Item {
    pub number: u64,
}

worth_program! {
    pub struct Catalog;
    name: "reset",
    entities: [Item],
    abilities: [Operations],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

struct ParkRead {
    disk: RamMedia,
    parked: SyncSender<()>,
    resume: Mutex<Receiver<()>>,
}

impl Media for ParkRead {
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        if name.starts_with("wal/") && offset == 0 {
            self.parked.send(()).unwrap();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(30))
                .unwrap();
        }
        self.disk.read_range(name, offset, len)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.disk.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.disk.sync(name, strength)
    }
    fn lock(&self) -> Result<WriterLease, Error> {
        self.disk.lock()
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.disk.write_at(name, offset, bytes)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.disk.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.disk.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.disk.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.disk.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.disk.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.disk.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.disk.observer()
    }
}

#[test]
fn empty_resume_supersedes_an_offer_during_wal_io() {
    use worth_query_host::Error as HostError;
    let (parked, ready) = sync_channel(1);
    let (release, resume) = sync_channel(1);
    let media = ParkRead {
        disk: RamMedia::new(&RamDisk::new()),
        parked,
        resume: Mutex::new(resume),
    };
    let config = || HomeConfig::new(HOME, clock(), CursorKey::new([2; 32]));
    let (home, _) = Home::<Catalog>::open(media, config()).unwrap();
    let principal = entrant(&home, "peer");
    let ability = Operations::Replicate.ability();
    let site = ReplicaSite::new(
        [3; 32],
        [4; 32],
        1,
        ability,
        [5; 32],
        (b"source", b"follower"),
    )
    .unwrap();
    grant(
        &home,
        ("replicate", principal),
        &[ability],
        site.target(HOME),
    );
    let source = home.replica_source(site.clone()).unwrap();
    let follower = || {
        Home::<Catalog>::builder(RamMedia::new(&RamDisk::new()), config())
            .open_replica(site.clone())
            .unwrap()
    };
    let old = follower();
    let (_, base) = source.next(principal, &[]).unwrap().unwrap();
    old.receive(&base).unwrap();
    old.apply().unwrap();
    let prior = old.resume().unwrap();
    let route = source.connect(principal, [6; 32], || {}).unwrap();
    route.acknowledge(&source, &prior, None).unwrap();
    home.governance().register_principal(b"new").unwrap();
    let fresh = std::thread::scope(|scope| {
        let sending = scope.spawn(|| route.next(&source, &prior));
        ready.recv_timeout(Duration::from_secs(30)).unwrap();
        let reset = source.next(principal, &[]);
        release.send(()).unwrap();
        assert!(matches!(
            sending.join().unwrap(),
            Err(HostError::ReplicaRole)
        ));
        reset.unwrap().unwrap()
    });
    assert!(!route.current().unwrap());
    assert!(matches!(
        route.acknowledge(&source, &prior, None),
        Err(HostError::ReplicaRole)
    ));
    let replacement = follower();
    assert_eq!(replacement.receive(&fresh.1).unwrap(), Some(fresh.0));
    replacement.apply().unwrap();
    let applied = replacement.resume().unwrap();
    assert!(source.next(principal, &applied).unwrap().is_none());
    assert!(matches!(
        source.next(principal, &prior),
        Err(HostError::OutsideCoverage)
    ));
}
