//! The locked vote decision reads the voter's authority for the purpose the
//! review was disclosed for.
use super::super::authority_instants::Turning;
use super::*;
use worth_authz::{Grant, PurposeId, Rights};
use worth_home::HomeConfig;
use worth_id::{HomeId, TableId};
use worth_store::RamMedia;
use worth_value::Timestamp;

const QUALITY: PurposeId = PurposeId::new(4);
const OPEN: i64 = 1_000_000;
const LAPSED: i64 = 1_000_010;

/// Principal 85 observes sensitive fields on `main` only for `QUALITY`, and
/// only until `LAPSED`. Its right to approve has neither bound.
fn world() -> (World, Arc<Turning>) {
    let time = Arc::new(Turning::default());
    time.set(OPEN, OPEN, 0);
    let disk = RamDisk::new();
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), time.clone());
    let home = Home::open(RamMedia::new(&disk), schema(), config)
        .unwrap()
        .0;
    let w = World::on(home, disk);
    let main = GrantTarget::Branch(MAIN);
    grant(
        &w.home,
        85,
        &[Ability::Enter, Ability::Read, Ability::Approve],
        main,
    );
    let sensitive = Grant::allow(
        EntityId::new(TableId::new(95), 1, 0),
        principal(85),
        Rights::of(&[Ability::ReadSensitive]),
        main,
    )
    .for_purpose(QUALITY)
    .expiring_at(Timestamp::from_unix_micros(LAPSED));
    w.home.act(MAIN, |tx| tx.grant(&sensitive)).unwrap();
    (w, time)
}

#[test]
fn a_purposed_disclosure_must_stand_through_the_recorded_vote() {
    let voter = Reader::new(principal(85)).for_purpose(Some(QUALITY));
    // The home's clock never goes back, so each turn votes in its own world.
    let vote = |turn| {
        let (w, time) = world();
        let p = w.plan(1);
        let before = w.home.last_lsn();
        time.set(OPEN, LAPSED, turn);
        let vote = w.home.record_approval(voter, p.proposal());
        assert_eq!(w.home.last_lsn() != before, vote.is_ok(), "turn {turn}");
        (vote, time.readings())
    };
    let (standing, readings) = vote(usize::MAX);
    standing.unwrap();
    assert!(readings > 1);
    for turn in 0..readings {
        let (lapsed, _) = vote(turn);
        assert!(lapsed.is_err(), "turn {turn}");
    }
}

#[test]
fn a_vote_is_refused_for_a_purpose_that_does_not_open_the_review() {
    let (w, _) = world();
    let p = w.plan(1);
    for purpose in [None, Some(PurposeId::new(5))] {
        let voter = Reader::new(principal(85)).for_purpose(purpose);
        let vote = w.home.record_approval(voter, p.proposal());
        assert!(matches!(vote, Err(Error::ReleaseUnavailable)), "{vote:?}");
    }
}
