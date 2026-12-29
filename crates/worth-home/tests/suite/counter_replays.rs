//! The same counter change can reach both heads through different commits.

use worth_home::{ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{ConflictKind, DurabilityPolicy, Error, Resolutions, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{clock, home, labelled, open, schema, SCORE};

fn fork(home: &Home, branch: BranchId) -> BranchId {
    home.fork(branch, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

fn set(home: &Home, branch: BranchId, row: EntityId, value: i64) -> CommitId {
    home.act(branch, |tx| tx.put(row, SCORE, vec![Value::Int(value)]))
        .unwrap()
        .1
        .commit()
        .unwrap()
}

fn start(home: &Home, value: i64) -> (EntityId, BranchId) {
    let row = labelled(home, "count", 1);
    set(home, MAIN, row, value);
    (row, fork(home, MAIN))
}

fn merge(home: &Home, target: BranchId, source: BranchId, row: EntityId, expected: i64) {
    let preview = home
        .preview_merge(target, source, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.is_empty(), "{preview:?}");
    let options = MergeOptions {
        expected: Some(preview.proposal.digest()),
        ..MergeOptions::default()
    };
    home.merge_branch(target, source, &options, None).unwrap();
    assert_eq!(
        home.begin(target, None).unwrap().get(row, SCORE).unwrap(),
        Some(vec![Value::Int(expected)])
    );
}

#[test]
fn equal_independent_increments_add_and_only_picked_deltas_are_shared() {
    let home = home();
    let (row, source) = start(&home, 0);
    set(&home, MAIN, row, 5);
    set(&home, source, row, 5);
    merge(&home, MAIN, source, row, 10);

    let source = fork(&home, MAIN);
    let plus = set(&home, source, row, 17);
    set(&home, source, row, 22);
    let minus = set(&home, source, row, 19);
    home.cherry_pick(MAIN, plus, ReplayActor::System, None)
        .unwrap();
    home.cherry_pick(MAIN, minus, ReplayActor::System, None)
        .unwrap();
    set(&home, MAIN, row, 19);
    // Two independent +5s, one +7 and one -3.
    merge(&home, MAIN, source, row, 24);
}

#[test]
fn a_pick_and_an_offsetting_edit_can_return_either_head_to_the_base() {
    for reverse in [false, true] {
        let home = home();
        let (row, source) = start(&home, 20);
        let change = set(&home, source, row, 25);
        home.cherry_pick(MAIN, change, ReplayActor::System, None)
            .unwrap();
        set(&home, source, row, 20);
        let (into, from) = if reverse {
            (source, MAIN)
        } else {
            (MAIN, source)
        };
        merge(&home, into, from, row, 20);
    }
}

#[test]
fn bounds_apply_to_the_union_including_negative_picks_after_reopen() {
    for (initial, limit) in [(95, 100), (5, 0)] {
        let disk = RamDisk::new();
        let clock = clock();
        let home = open(&disk, schema(), &clock);
        let (row, source) = start(&home, initial);
        let change = set(&home, source, row, limit);
        home.cherry_pick(MAIN, change, ReplayActor::System, None)
            .unwrap();
        // Recover one pick from its commit page and the other from the log.
        if limit == 100 {
            home.checkpoint().unwrap();
        }
        disk.crash();
        drop(home);
        let reopened = open(&disk, schema(), &clock);
        merge(&reopened, MAIN, source, row, limit);
    }
}

#[test]
fn a_shared_delta_cannot_mask_a_real_range_conflict() {
    for (initial, picked, head) in [(95, 90, 96), (5, 10, 4)] {
        let home = home();
        let (row, source) = start(&home, initial);
        let change = set(&home, source, row, picked);
        home.cherry_pick(MAIN, change, ReplayActor::System, None)
            .unwrap();
        set(&home, source, row, head);
        set(&home, MAIN, row, head);
        let preview = home
            .preview_merge(MAIN, source, &Resolutions::new(), &unbounded_work())
            .unwrap();
        assert_eq!(preview.conflicts.len(), 1);
        assert_eq!(preview.conflicts[0].kind(), ConflictKind::CounterOutOfRange);
        assert!(matches!(
            home.merge_branch(MAIN, source, &MergeOptions::default(), None),
            Err(Error::MergeConflicts { conflicts: 1 })
        ));
    }
}

#[test]
fn distinct_criss_cross_bases_count_each_shared_increment_once() {
    let home = home();
    let (row, right) = start(&home, 10);
    set(&home, MAIN, row, 12);
    let left = fork(&home, MAIN);
    set(&home, right, row, 13);
    merge(&home, MAIN, right, row, 15);
    merge(&home, right, left, row, 15);
    let change = set(&home, right, row, 20);
    home.cherry_pick(MAIN, change, ReplayActor::System, None)
        .unwrap();
    merge(&home, MAIN, right, row, 20);
}

#[test]
fn picking_a_pick_and_repeating_the_original_share_one_increment() {
    let home = home();
    let (row, source) = start(&home, 0);
    let relay = fork(&home, MAIN);
    let original = set(&home, source, row, 5);
    let forwarded = home
        .cherry_pick(relay, original, ReplayActor::System, None)
        .unwrap()
        .commit()
        .unwrap();
    home.cherry_pick(MAIN, forwarded, ReplayActor::System, None)
        .unwrap();
    home.cherry_pick(MAIN, original, ReplayActor::System, None)
        .unwrap();
    merge(&home, MAIN, source, row, 5);
}

#[test]
fn a_pick_already_carried_by_both_criss_cross_bases_stays_in_the_base() {
    let home = home();
    let (row, right) = start(&home, 10);
    let change = set(&home, right, row, 15);
    home.cherry_pick(MAIN, change, ReplayActor::System, None)
        .unwrap();
    let left = fork(&home, MAIN);
    merge(&home, MAIN, right, row, 15);
    merge(&home, right, left, row, 15);
    set(&home, MAIN, row, 16);
    set(&home, right, row, 17);
    merge(&home, MAIN, right, row, 18);
}

#[test]
fn a_picked_merge_carries_its_first_parent_delta() {
    let home = home();
    let (row, right) = start(&home, 10);
    let left = fork(&home, MAIN);
    set(&home, left, row, 12);
    set(&home, right, row, 13);
    merge(&home, left, right, row, 15);
    let joined = home.branch(left).unwrap().head();
    home.cherry_pick(MAIN, joined, ReplayActor::System, None)
        .unwrap();
    merge(&home, MAIN, left, row, 15);
}

mod contributions;

#[test]
fn reviewed_zero_total_releases_origins_after_restart() {
    use super::fixture::LABEL;
    use super::reviewed_revert::{self as reviewed, WHO};
    let disk = RamDisk::new();
    let reopen = || open(&disk, reviewed::schema(), &clock());
    let home = reopen();
    let row = reviewed::seed(&home);
    set(&home, MAIN, row, 0);
    let source = fork(&home, MAIN);
    home.act(MAIN, |tx| tx.put(row, LABEL, vec![Value::Int(7)]))
        .unwrap();
    let plus = set(&home, source, row, 5);
    set(&home, source, row, 0);
    merge(&home, MAIN, source, row, 0);
    let selected = home.branch(MAIN).unwrap().head();
    let r = home.review_revert(MAIN, selected, WHO.into()).unwrap();
    let shown = r.inspect(&home, None).unwrap();
    let landed = home.land_revert(MAIN, WHO.into(), shown).unwrap();
    assert!(landed.changed());
    drop(home);
    let home = reopen();
    assert_eq!(home.branch(MAIN).unwrap().head(), landed.commit().unwrap());
    let score = || {
        let fields = home
            .begin(MAIN, None)
            .unwrap()
            .get(row, SCORE)
            .unwrap()
            .unwrap();
        let [Value::Int(n)] = fields.as_slice() else {
            panic!("one counter")
        };
        *n
    };
    let before = score();
    home.cherry_pick(MAIN, plus, ReplayActor::System, None)
        .unwrap();
    assert_eq!([before, score()], reviewed::vectors()[6..8]);
}
