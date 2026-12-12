//! The authority clock never reads earlier than a reading carried by the last
//! durable write, checkpoint or WAL record: an elevation seen lapsed stays
//! lapsed across a close, or a crash, and a reopen with the wall clock set
//! back. A transaction is judged at the instant it commits, so a grant
//! lapsing after it began admits nothing.

use std::sync::atomic::AtomicI64;
use std::sync::Arc;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, HomeId, TableId};
use worth_relational::{Error, Home, HomeConfig, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, Timestamp, Value};

use super::emergency_elevation::{request, SetClock, RESPONDER, TTL};
use super::fixture::{admit, labelled, lifecycle, principal, schema, text, LABEL, NODE};

const SECOND: i64 = 1_000_000;

fn open_on(disk: &RamDisk, clock: &Arc<SetClock>) -> Home {
    let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock.clone());
    Home::open(RamMedia::new(disk), schema(), config).unwrap().0
}

fn sees(home: &Home, node: EntityId) -> bool {
    let view = home.view(MAIN, principal(RESPONDER), None).unwrap();
    view.get(node, LABEL).unwrap().is_some()
}

/// A home whose responder has broken glass on main for a minute from the
/// first second, and a row only that elevation discloses to them.
fn elevated(disk: &RamDisk, clock: &Arc<SetClock>) -> (Home, EntityId) {
    let home = open_on(disk, clock);
    admit(
        &home,
        principal(RESPONDER),
        super::fixture::SCOPE,
        &[Ability::Read],
    );
    let sealed = home
        .act(MAIN, |tx| {
            tx.grant(&Grant::allow(
                EntityId::new(TableId::new(95), 1, 0),
                principal(RESPONDER),
                Rights::of(&[Ability::BreakGlass]),
                GrantTarget::Branch(MAIN),
            ))?;
            let node = tx.create(NODE, 0, worth_id::ScopeKey::new(2))?;
            tx.put(node, LABEL, vec![text("incident"), Value::Int(1)])?;
            Ok(node)
        })
        .unwrap()
        .0;
    home.activate_break_glass(&request(TTL)).unwrap();
    assert!(sees(&home, sealed));
    (home, sealed)
}

#[test]
fn an_elevation_seen_lapsed_stays_lapsed_across_a_reopen_with_the_clock_set_back() {
    let (disk, clock) = (RamDisk::new(), Arc::new(SetClock(AtomicI64::new(SECOND))));
    let (home, sealed) = elevated(&disk, &clock);
    clock.shift(120 * SECOND);
    assert!(!sees(&home, sealed), "lapsed after its minute");
    home.close(worth_relational::no_record).unwrap();
    drop(home);
    clock.shift(-90 * SECOND);
    let reopened = open_on(&disk, &clock);
    assert!(
        !sees(&reopened, sealed),
        "a wall clock set back into the window never restores it"
    );
}

#[test]
fn a_commit_after_an_elevation_lapses_keeps_it_lapsed_across_a_crash_with_the_clock_set_back() {
    let (disk, clock) = (RamDisk::new(), Arc::new(SetClock(AtomicI64::new(SECOND))));
    let (home, sealed) = elevated(&disk, &clock);
    clock.shift(120 * SECOND);
    // Read off the wall, not the home, so nothing but the commit itself
    // advances the home's clock.
    let committed_at = clock.wall().unwrap();
    labelled(&home, "after the lapse", 2);
    // A crash: no checkpoint, no close; only the WAL survives.
    drop(home);
    clock.shift(-90 * SECOND);
    let reopened = open_on(&disk, &clock);
    assert!(
        reopened.clock().unwrap() >= committed_at,
        "the clock resumes from the last commit's reading"
    );
    assert!(
        !sees(&reopened, sealed),
        "a wall clock set back into the window never restores it"
    );
}

#[test]
fn a_transaction_begun_before_its_grant_lapses_commits_nothing_after() {
    let clock = Arc::new(SetClock(AtomicI64::new(SECOND)));
    let home = open_on(&RamDisk::new(), &clock);
    let node = labelled(&home, "draft", 1);
    let writer = principal(RESPONDER);
    home.act(MAIN, |tx| {
        tx.set_principal(writer, true)?;
        lifecycle(tx, writer, MAIN)?;
        tx.grant(
            &Grant::allow(
                EntityId::new(TableId::new(95), 2, 0),
                writer,
                Rights::of(&[Ability::Write]),
                GrantTarget::Scope(super::fixture::SCOPE),
            )
            .expiring_at(Timestamp::from_unix_micros(11 * SECOND)),
        )
    })
    .unwrap();
    let mut tx = home.begin(MAIN, Some(writer)).unwrap();
    tx.put(node, LABEL, vec![text("late"), Value::Int(2)])
        .unwrap();
    clock.shift(20 * SECOND);
    let outcome = home.commit(tx).into_result();
    assert!(matches!(outcome, Err(Error::Authz(_))), "{outcome:?}");
}

#[test]
fn voting_home_renews_before_sealing_a_long_principal_transaction() {
    use worth_store::{ClusterConfig, ClusterGenesis, StoreSource, Voter, VoterWitness};
    let clock = super::fixture::clock();
    let config = super::fixture::config(&clock);
    let [a, b, c] = [[1; 32], [2; 32], [3; 32]];
    let seeds = [[31; 32], [62; 32], [57; 32]];
    let genesis = ClusterGenesis {
        home: HomeId::from_bytes([9; 16]),
        lineage: [5; 32],
        release: [6; 32],
        cluster_id: [7; 32],
        members: [a, b, c],
        witnesses: seeds.map(VoterWitness::derive_pin),
        epoch_floor: 0,
    };
    let provision = |key| {
        let source = StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new())));
        let witness = VoterWitness::enroll(
            RamMedia::new(&RamDisk::new()),
            seeds[genesis.members.iter().position(|k| *k == key).unwrap()],
        )
        .unwrap();
        config
            .open_voter(
                source,
                witness
                    .bind(ClusterConfig::new(genesis, key).unwrap())
                    .unwrap(),
                true,
            )
            .unwrap()
    };
    let follower = Voter::new(provision(b), Arc::new(|_, _| None)).unwrap();
    let voter = Arc::new(
        Voter::new(
            provision(a),
            Arc::new(move |peer, bytes| {
                if peer != b {
                    return None;
                }
                follower.receive(a, bytes, &|| false).ok()
            }),
        )
        .unwrap(),
    );
    let home = Home::campaign(voter.clone(), schema(), config).unwrap();
    let node = labelled(&home, "draft", 1);
    let writer = principal(RESPONDER);
    admit(
        &home,
        writer,
        super::fixture::SCOPE,
        &[Ability::Write, Ability::Read],
    );
    let mut tx = home.begin(MAIN, Some(writer)).unwrap();
    tx.put(node, LABEL, vec![text("final"), Value::Int(2)])
        .unwrap();
    let before = voter.status().unwrap().committed.lsn;
    clock.advance(std::time::Duration::from_secs(15)).unwrap();
    // No intervening host read can renew the reservation for this commit.
    home.commit(tx).into_result().unwrap();
    let current = voter.status().unwrap();
    assert_eq!(current.committed.lsn, before + 2);
    assert!(current.authority_floor >= 26_000_000);
    assert!(home
        .view(MAIN, writer, None)
        .unwrap()
        .get(node, LABEL)
        .unwrap()
        .is_some());
}
