//! A grouped view tells its principal nothing it may not read: a row whose
//! key is withheld joins no bucket, exactly as a row with no key, an edit
//! to a withheld folded value is as if it never happened, and a revocation
//! inside a debounce window wakes it at once and removes every bucket only
//! revoked rows held.

use std::collections::BTreeMap;
use std::time::Duration;

use worth_query_host::{Aggregate, Frame, GrantTarget, GroupDelta, Pace, TickSpan};

use worth_query_ops::{LiveStats, OpsLiveGroupExt};

use super::super::fixture::text;
use super::{
    commit, fold, key, regions, set, world, Account, Board, Key, Labels, World, BRANCH_OFFICE,
};

type DeskFrame = Frame<BTreeMap<Option<Key>, Aggregate>, Vec<GroupDelta<Option<Key>>>>;

/// Everything the auditor is told by a view of its desks' balances while
/// the editor edits the branch office's account, whose desk the auditor
/// may not read and which is `desk`.
fn desks_told(desk: Option<&str>) -> Vec<(DeskFrame, LiveStats, u64)> {
    let World {
        editor, auditor, ..
    } = world();
    let shared = super::insert(&editor, "shared", "us", 1);
    set(&editor, shared, Account::DESK, Some(key("d0")));
    let office = commit(&editor, |w| {
        w.in_scope(BRANCH_OFFICE);
        let mut row = super::account("office", "eu", 2);
        row.desk = desk.map(key);
        w.insert(row)
    });
    let live = auditor.live(Labels, Pace::immediate()).unwrap();
    let mut board = Board::new(live.grouped(Account::DESK, Account::BALANCE));
    let mut told = Vec::new();
    let mut step = |board: &mut Board<Labels, Option<Key>>| {
        let frame = board.poll();
        told.push((frame, board.live.stats(), board.wakes()));
    };
    step(&mut board);
    set(&editor, office, Account::BALANCE, 5);
    step(&mut board);
    set(&editor, shared, Account::BALANCE, 7);
    step(&mut board);
    commit(&editor, |w| w.delete(office));
    step(&mut board);
    told
}

#[test]
fn a_withheld_key_is_told_exactly_as_an_absent_one() {
    let withheld = desks_told(Some("d1"));
    assert_eq!(withheld, desks_told(None), "the twins are told alike");
    let Frame::Reset(desks) = &withheld[0].0 else {
        panic!("the first poll resets")
    };
    assert_eq!(desks.len(), 1, "only the desk it reads: {desks:?}");
    assert_eq!(desks[&Some(key("d0"))], fold(&[1]));
}

/// Everything the auditor is told by a view of its exposure by region when
/// the editor sets the branch office account's exposure, which the auditor
/// may not read, to each of `exposures`.
fn exposure_told(
    exposures: &[i64],
) -> Vec<(
    Frame<BTreeMap<Key, Aggregate>, Vec<GroupDelta<Key>>>,
    LiveStats,
    u64,
)> {
    let World {
        editor, auditor, ..
    } = world();
    let shared = super::insert(&editor, "shared", "us", 1);
    let office = commit(&editor, |w| {
        w.in_scope(BRANCH_OFFICE);
        w.insert(super::account("office", "us", 2))
    });
    let live = auditor.live(Labels, Pace::immediate()).unwrap();
    let mut board = Board::new(live.grouped(Account::REGION, Account::EXPOSURE));
    let mut told = vec![(board.poll(), board.live.stats(), board.wakes())];
    for exposure in exposures {
        set(&editor, office, Account::EXPOSURE, *exposure);
        told.push((board.poll(), board.live.stats(), board.wakes()));
    }
    set(&editor, shared, Account::EXPOSURE, 3);
    told.push((board.poll(), board.live.stats(), board.wakes()));
    told
}

#[test]
fn an_edit_to_a_withheld_folded_value_is_as_if_it_never_happened() {
    let edited = exposure_told(&[90, -4]);
    let quiet = exposure_told(&[0, 0]);
    assert_eq!(edited, quiet, "the twins are told alike");
    assert_eq!((edited[1].0.clone(), edited[1].2), (Frame::Quiet, 0));
    let Frame::Delta(changes) = &edited[3].0 else {
        panic!("a readable exposure is told")
    };
    assert_eq!(changes.len(), 1);
}

#[test]
fn a_revocation_inside_a_debounce_window_wakes_at_once_and_evicts_its_buckets() {
    let World {
        clock,
        home,
        editor,
        viewer,
        ..
    } = world();
    let shared = super::insert(&editor, "shared", "us", 1);
    commit(&editor, |w| {
        w.in_scope(BRANCH_OFFICE);
        w.insert(super::account("office", "eu", 2))?;
        w.insert(super::account("office2", "us", 4))
    });
    let pace = Pace::debounce(TickSpan::new(1_000_000).unwrap());
    let live = viewer.live(super::OpenLabels, pace).unwrap();
    let mut board = Board::new(live.grouped(Account::REGION, Account::BALANCE));
    board.poll();
    assert_eq!(board.groups[&key("us")], fold(&[1, 4]));
    set(&editor, shared, Account::NOTE, text("unwatched"));
    set(&editor, shared, Account::BALANCE, 6);
    assert!(matches!(board.poll(), Frame::Pending { .. }), "debounced");
    let woken = board.wakes();
    clock.advance(Duration::from_millis(100)).unwrap();
    let grant = worth_query_host::grant_named(b"viewer@office");
    (home
        .govern(|tx| tx.revoke(GrantTarget::Scope(BRANCH_OFFICE), grant))
        .map(|_| ()))
    .unwrap();
    assert_eq!(board.wakes(), woken + 1, "the revocation wakes it at once");
    let Frame::Delta(changes) = board.poll() else {
        panic!("a delta at once")
    };
    assert!(changes.contains(&worth_query_host::GroupDelta::Remove { key: key("eu") }));
    assert_eq!(board.groups, regions(&viewer));
    assert_eq!(board.groups[&key("us")], fold(&[6]));
}
