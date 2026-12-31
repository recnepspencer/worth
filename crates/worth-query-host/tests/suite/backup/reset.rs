//! Reset an authenticated route while it is reading an original WAL frame.
use crate::suite::fixture::{clock, entrant, grant, ParkedReads, HOME};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAbilities, WorthSchema,
};
use worth_query_host::{CursorKey, Home, HomeConfig, RamDisk, RamMedia, ReplicaSite};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "reset.operations")]
pub enum Operations {
    Replicate,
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

#[test]
fn empty_resume_supersedes_an_offer_during_wal_io() {
    use worth_query_host::{Error as HostError, StoreError};
    let (media, parked) = ParkedReads::of(&RamDisk::new(), |name, offset| {
        name.starts_with("wal/") && offset == 0
    });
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
    home.govern(|tx| tx.set_principal(b"new", true)).unwrap();
    let fresh = std::thread::scope(|scope| {
        let sending = scope.spawn(|| route.next(&source, &prior));
        parked.arrived();
        let reset = source.next(principal, &[]);
        parked.resume();
        assert!(matches!(
            sending.join().unwrap(),
            Err(HostError::Store(e)) if matches!(&*e, StoreError::ReplicaRole)
        ));
        reset.unwrap().unwrap()
    });
    assert!(!route.current().unwrap());
    assert!(matches!(
        route.acknowledge(&source, &prior, None),
        Err(HostError::Store(e)) if matches!(&*e, StoreError::ReplicaRole)
    ));
    let replacement = follower();
    assert_eq!(replacement.receive(&fresh.1).unwrap(), Some(fresh.0));
    replacement.apply().unwrap();
    let applied = replacement.resume().unwrap();
    assert!(source.next(principal, &applied).unwrap().is_none());
    assert!(matches!(
        source.next(principal, &prior),
        Err(HostError::Store(e)) if matches!(&*e, StoreError::OutsideCoverage)
    ));
}
