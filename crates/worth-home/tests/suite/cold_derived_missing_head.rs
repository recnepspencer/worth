//! Missing non-genesis derived heads: fast-forwarding to an earlier source
//! head leaves the target branch without a derived entry, so subsequent empty
//! gestures, genesis redo over uncaptured births, and scope-moving commits
//! followed by undo must never fabricate stale or empty cold parts.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, InvariantDecl, InvariantScope,
    Schema, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::{
    fixture::{clock, open, SCOPE},
    gates::{spawn, Gate},
};

const ITEM: TableId = TableId::new(78);
const INPUT: SchemaAspectId = SchemaAspectId::new(1);
const DOUBLED: SchemaAspectId = SchemaAspectId::new(2);

fn schema(gate: Option<Arc<Gate>>) -> Schema {
    let open_f = FieldPolicy::Open;
    let builder = Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::field(INPUT, ITEM, open_f))
        .aspect(AspectDecl::field(DOUBLED, ITEM, open_f))
        .derived(DerivedDecl::tracked(DOUBLED, |r, id| {
            let Some(fields) = r.get(id, INPUT)? else {
                return Ok(DerivedOutput::Absent);
            };
            let [Value::Int(v)] = fields.as_ref() else {
                panic!("integer");
            };
            Ok(DerivedOutput::Inline(vec![Value::Int(v * 2)]))
        }));
    let builder = match gate {
        None => builder,
        Some(gate) => builder.invariant(InvariantDecl::new(
            ("checked input", ITEM),
            &[INPUT],
            |changed| Ok(InvariantScope::Row(changed.entity)),
            move |_, _, _| {
                gate.pass();
                Ok(())
            },
        )),
    };
    builder.build().unwrap()
}

/// Deterministically places `MAIN` at non-genesis commit `c1` (a pure birth of
/// `item` with `INPUT = 2, DOUBLED = 4`) while `MAIN` has no derived head entry
/// because `feature` advanced to `c2` while `merge_branch` was paused inside
/// `reconcile_by_law` prior to acquiring branch lanes.
fn main_without_derived_head() -> (Arc<Home>, EntityId, RamDisk) {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema(None), &clock);
    let feature = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let (item, _) = home
        .act(feature, |tx| {
            let id = tx.create(ITEM, 0, SCOPE)?;
            tx.put(id, INPUT, vec![Value::Int(2)])?;
            Ok(id)
        })
        .unwrap();
    home.close().unwrap();
    drop(home);

    let gate = Arc::new(Gate::default());
    gate.arm();
    let home = Arc::new(open(&disk, schema(Some(gate.clone())), &clock));
    let merging = home.clone();
    let worker = spawn(move || {
        merging
            .merge_branch(MAIN, feature, &MergeOptions::default(), None)
            .unwrap();
    });
    gate.await_parked();
    home.act(feature, |tx| tx.put(item, INPUT, vec![Value::Int(3)]))
        .unwrap();
    gate.release();
    worker.finish("fast-forward merge");
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(item, DOUBLED).unwrap(),
        Some(vec![Value::Int(4)])
    );
    (home, item, disk)
}

#[test]
fn a_mixed_commit_after_a_live_rebuild_replays_without_the_missing_head() {
    let (home, item, disk) = main_without_derived_head();
    // Only the live writer rebuilds the graph at this non-genesis head.
    home.act(MAIN, |tx| tx.put(item, INPUT, vec![Value::Int(5)]))
        .unwrap();
    let (item2, _) = home
        .act(MAIN, |tx| {
            tx.put(item, INPUT, vec![Value::Int(7)])?;
            let item2 = tx.create(ITEM, 0, SCOPE)?;
            tx.put(item2, INPUT, vec![Value::Int(11)])?;
            Ok(item2)
        })
        .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(Some(Arc::new(Gate::default()))), &clock());
    assert_eq!(reopened.branch(MAIN).unwrap().head(), head);
    let doubled = |id| {
        reopened
            .begin(MAIN, None)
            .unwrap()
            .get(id, DOUBLED)
            .unwrap()
    };
    assert_eq!(doubled(item), Some(vec![Value::Int(14)]));
    assert_eq!(doubled(item2), Some(vec![Value::Int(22)]));
    reopened
        .act(MAIN, |tx| tx.put(item, INPUT, vec![Value::Int(13)]))
        .unwrap();
    assert_eq!(doubled(item), Some(vec![Value::Int(26)]));
    assert_eq!(doubled(item2), Some(vec![Value::Int(22)]));
}

#[test]
fn an_empty_gesture_after_a_missing_derived_head_still_settles_future_edits() {
    let (home, item, _) = main_without_derived_head();
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap();
    home.act(MAIN, |tx| tx.put(item, INPUT, vec![Value::Int(50)]))
        .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(item, DOUBLED).unwrap(),
        Some(vec![Value::Int(100)])
    );
}

#[test]
fn redoing_an_uncaptured_birth_from_genesis_still_settles_future_edits() {
    let (home, item, _) = main_without_derived_head();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    home.act(MAIN, |tx| tx.put(item, INPUT, vec![Value::Int(30)]))
        .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(item, DOUBLED).unwrap(),
        Some(vec![Value::Int(60)])
    );
}

#[test]
fn moving_scope_and_undoing_after_a_missing_derived_head_keeps_derived_state_sound() {
    let (home, item, _) = main_without_derived_head();
    home.act(MAIN, |tx| {
        tx.move_scope(item, ScopeKey::__from_raw_storage(9))
    })
    .unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.act(MAIN, |tx| tx.put(item, INPUT, vec![Value::Int(25)]))
        .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(item, DOUBLED).unwrap(),
        Some(vec![Value::Int(50)])
    );
}
