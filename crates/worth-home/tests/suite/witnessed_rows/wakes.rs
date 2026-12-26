//! A witness that moves takes its settled rows along for whoever watches
//! them, though not one stored cell of theirs changes.

use worth_authz::{RebacPolicy, RelationKind};
use worth_home::{ForkNote, Subscription};
use worth_relational::{DurabilityPolicy, IndexDecl, RelationDecl, Resolutions, WatchFootprint};

use super::*;
use crate::suite::fixture::{lifecycle, told};

/// Watches the settled table alone.
fn watch(world: &World) -> Subscription {
    let watch = world.home.subscribe(MAIN, READER).unwrap();
    let footprint = WatchFootprint::new().with(PAIR, GAP);
    watch.narrow(footprint).unwrap();
    watch
}

/// The rows one poll tells of, and what it missed.
fn poll(watch: &Subscription) -> (Vec<EntityId>, u64) {
    let (changes, lagged) = told(watch);
    let rows = changes.iter().flat_map(|change| change.rows.iter());
    (rows.map(|row| row.entity()).collect(), lagged)
}

const QUIET: (Vec<EntityId>, u64) = (Vec::new(), 0);

#[test]
fn a_witness_leaving_or_returning_tells_the_row_and_nothing_else() {
    let world = world(false);
    let row = world.pair();
    world.admit(&[OWNERS[0], OWNERS[1], OWNERS[2], APART]);
    let watch = watch(&world);
    let place = |scope| world.act(|tx| tx.move_scope(world.parts[1], scope));
    place(APART);
    assert_eq!(poll(&watch), QUIET, "the reader still sees all of it");
    place(DENIED);
    assert_eq!(poll(&watch), (vec![row], 0));
    assert!(world.settled().is_empty());
    world.act(|tx| meet(tx, world.parts, 8));
    assert_eq!(poll(&watch), QUIET, "a hidden row changed");
    place(OWNERS[1]);
    assert_eq!(poll(&watch), (vec![row], 0));
    world.act(|tx| {
        meet(tx, world.parts, 9)?;
        tx.move_scope(world.parts[1], APART)
    });
    assert_eq!(poll(&watch), (vec![row], 0), "moved and rewritten at once");
}

#[test]
fn nothing_wakes_without_the_row_or_without_the_rights() {
    for (twin, scopes) in [(true, &OWNERS[..]), (false, &OWNERS[..2])] {
        let world = world(twin);
        world.admit(scopes);
        let watch = watch(&world);
        for scope in [DENIED, OWNERS[1]] {
            world.act(|tx| tx.move_scope(world.parts[1], scope));
            assert_eq!(poll(&watch), QUIET);
        }
    }
}

#[test]
fn a_watch_of_one_value_drops_the_row_only_if_it_holds_that_value() {
    let ranked = parts(false).index(IndexDecl::Ordered {
        aspect: GAP,
        field: 0,
    });
    let home = opened(ranked);
    let parts = home.act(MAIN, one_of_each).unwrap().0;
    let world = World { home, parts };
    // The row's one field holds an `Int` here, the kind a watch narrows to.
    world.act(|tx| {
        let fields = [
            Value::Int(7),
            Value::Entity(parts[1]),
            Value::Entity(parts[2]),
        ];
        tx.put(parts[0], MEETS, fields.to_vec())
    });
    let row = world.pair();
    world.admit(&OWNERS);
    let ranged = |low, high| {
        let range = (low, high);
        (world.home)
            .subscribe_range(MAIN, READER, GAP, 0, range)
            .unwrap()
    };
    let (holds, misses) = (ranged(5, 7), ranged(8, 9));
    let equal = world.home.subscribe(MAIN, READER).unwrap();
    let footprint = WatchFootprint::new().with(PAIR, GAP);
    equal.narrow(footprint.with_int_equality(GAP, 7)).unwrap();
    world.act(|tx| tx.move_scope(parts[2], DENIED));
    assert_eq!(poll(&holds), (vec![row], 0));
    assert_eq!(poll(&equal), (vec![row], 0));
    assert_eq!(poll(&misses), QUIET);
}

#[test]
fn a_diff_tells_a_row_whose_witness_moved() {
    for twin in [false, true] {
        let world = world(twin);
        world.admit(&OWNERS);
        let before = world.view();
        world.act(|tx| tx.move_scope(world.parts[2], DENIED));
        let after = world.view();
        let footprint = WatchFootprint::new().with(PAIR, GAP);
        let stood = before.entities(PAIR, None).unwrap();
        let reopened = (world.home)
            .view(MAIN, READER, Some(before.commit()))
            .unwrap();
        assert!(reopened.entities(PAIR, None).unwrap().is_empty());
        for from in [&before, &reopened] {
            let changed = after.changed_rows_within(from, &footprint, 10).unwrap();
            assert_eq!(changed.unwrap(), stood);
        }
        let values = after.diff_from(&reopened).unwrap();
        assert!(values.iter().all(|diff| diff.entity.table() != PAIR));
        let diffs = after.diff_from(&before).unwrap();
        let gone = diffs.iter().filter(|diff| diff.entity.table() == PAIR);
        assert!(gone
            .clone()
            .all(|d| d.before.is_some() && d.after.is_none()));
        assert_eq!(gone.count() > 0, !twin);
    }
}

#[test]
fn a_merge_review_tells_a_row_whose_witness_the_merge_moves() {
    let landed = |twin| {
        let world = world(twin);
        world.admit(&OWNERS);
        let source = (world.home)
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        world.act(|tx| lifecycle(tx, READER, source));
        // An edit of the target makes this a merge of two histories.
        world.act(|tx| tx.create(PART, 4, OWNERS[0]).map(drop));
        let moved = |tx: &mut Tx| tx.move_scope(world.parts[2], DENIED);
        world.home.act(source, moved).unwrap();
        let review = (world.home)
            .ref_transaction(MAIN, READER.into())
            .review_merge(source, &Resolutions::new(), READER, &Default::default());
        let landing = review.unwrap().0;
        assert!(!landing.preview.fast_forward);
        let rows = landing.landed.unwrap().rows;
        let settled = rows.iter().filter(|row| row.entity.table() == PAIR);
        settled
            .filter(|r| r.before.is_some() && r.after.is_none())
            .count()
    };
    assert_eq!(landed(true), 0);
    assert!(landed(false) > 0);
}

/// Under a policy that inherits, a witness is read through its owner. A cut
/// edge changes who may read it with no placement moving.
#[test]
fn a_witness_cut_from_the_owner_it_was_read_through_takes_the_row_along() {
    const HOLDS: u32 = 1;
    let schema = parts(false)
        .relation(RelationDecl::new(HOLDS, PART, PART))
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(HOLDS)));
    let home = opened(schema);
    let made = home.act(MAIN, |tx| {
        let mut create = |owner| tx.create(PART, 4, owner);
        let parts = [create(OWNERS[0])?, create(OWNERS[1])?, create(DENIED)?];
        let parent = create(DENIED)?;
        for (from, to) in [(parent, parts[2]), (parts[2], parent)] {
            tx.relate(HOLDS, from, to)?;
        }
        meet(tx, parts, 7).map(|()| (parts, parent))
    });
    let (parts, parent) = made.unwrap().0;
    let world = World { home, parts };
    world.admit(&OWNERS[..2]);
    world.act(|tx| {
        let id = EntityId::new(TableId::new(96), 50, 0);
        let rights = Rights::of(&[Ability::Read]);
        tx.grant(&Grant::allow(
            id,
            READER,
            rights,
            GrantTarget::Entity(parent),
        ))
    });
    let before = world.view();
    assert_eq!(world.settled().len(), 1, "read through its owner");
    let watch = watch(&world);
    world.act(|tx| {
        tx.unrelate(HOLDS, parent, parts[2])?;
        tx.unrelate(HOLDS, parts[2], parent)
    });
    assert!(world.settled().is_empty());
    let (_, lagged) = poll(&watch);
    assert!(lagged > 0, "the page is read again");
    let diffs = world.view().diff_from(&before).unwrap();
    assert!(diffs.iter().any(|diff| diff.entity.table() == PAIR));
}
