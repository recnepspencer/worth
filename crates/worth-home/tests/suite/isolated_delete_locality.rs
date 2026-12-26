//! Partition-isolated entity-reference deletes read only the target's
//! incoming reverse-reference range (O(log N + incoming_refs)) instead of
//! scanning the whole branch, so concurrent unrelated creates commit without
//! false conflict while referencing creates still refuse or conflict.

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_relational::{
    cluster_of, AspectDecl, ConflictReason, DurabilityPolicy, Error, Schema, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, GraphBreach, SystemClock, Value};

use super::fixture::{clock, config, NODE};

const REF: SchemaAspectId = SchemaAspectId::new(1);
const NORTH: ScopeKey = ScopeKey::__from_raw_storage(1);
const SOUTH: ScopeKey = ScopeKey::__from_raw_storage(2);

fn open_isolated() -> Home {
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::field(REF, NODE, FieldPolicy::Open).isolated())
        .build()
        .unwrap();
    let disk = RamDisk::new();
    Home::open(RamMedia::new(&disk), schema, config(&clock()))
        .unwrap()
        .0
}

fn populate(home: &Home, count: usize) -> (EntityId, EntityId) {
    let mut first = None;
    let mut anchor = None;
    for chunk_start in (0..count).step_by(500) {
        let chunk_len = (count - chunk_start).min(500);
        let (f, a) = home
            .act(MAIN, |tx| {
                let mut local_first = None;
                let mut prev = anchor;
                for _ in 0..chunk_len {
                    let id = tx.create(NODE, cluster_of(NORTH), NORTH)?;
                    if local_first.is_none() {
                        local_first = Some(id);
                    }
                    if let Some(target) = prev {
                        // Reference the previous entity (except from the second
                        // entity so `first` stays unreferenced).
                        if first.is_some() {
                            tx.put(id, REF, vec![Value::Entity(target)])?;
                        }
                    }
                    prev = Some(id);
                }
                Ok((local_first.unwrap(), prev.unwrap()))
            })
            .unwrap()
            .0;
        if first.is_none() {
            first = Some(f);
        }
        anchor = Some(a);
    }
    (first.unwrap(), anchor.unwrap())
}

#[test]
fn deleting_entity_with_isolated_aspect_does_not_conflict_with_concurrent_unrelated_create() {
    let home = open_isolated();
    let (target, anchor) = populate(&home, 10_000);

    // Begin two concurrent transactions on the same head.
    let mut tx_delete = home.begin(MAIN, None).unwrap();
    let mut tx_create = home.begin(MAIN, None).unwrap();

    // Concurrent unrelated create with its own isolated reference commits first.
    let unrelated = tx_create.create(NODE, cluster_of(NORTH), NORTH).unwrap();
    tx_create
        .put(unrelated, REF, vec![Value::Entity(anchor)])
        .unwrap();
    home.commit(tx_create).into_result().unwrap();

    // Deleting the unreferenced target must rebase and commit without false conflict.
    tx_delete.delete(target).unwrap();
    home.commit(tx_delete)
        .into_result()
        .expect("deleting an unreferenced entity must not conflict with an unrelated create");
}

#[test]
fn deleting_entity_referenced_by_isolated_aspect_refuses_even_under_concurrent_create() {
    let home = open_isolated();
    let (target, other) = home
        .act(MAIN, |tx| {
            Ok((
                tx.create(NODE, cluster_of(NORTH), NORTH)?,
                tx.create(NODE, cluster_of(NORTH), NORTH)?,
            ))
        })
        .unwrap()
        .0;

    // Concurrent referencing create vs delete of target must conflict at the fence.
    let mut tx_delete = home.begin(MAIN, None).unwrap();
    let mut tx_ref = home.begin(MAIN, None).unwrap();
    let referrer = tx_ref.create(NODE, cluster_of(NORTH), NORTH).unwrap();
    tx_ref
        .put(referrer, REF, vec![Value::Entity(target)])
        .unwrap();
    home.commit(tx_ref).into_result().unwrap();

    tx_delete.delete(target).unwrap();
    let conflict = home.commit(tx_delete).into_result();
    assert!(
        matches!(
            conflict,
            Err(Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "concurrent create referencing target must conflict with target delete, got {conflict:?}"
    );

    // Direct delete of referenced target refuses with CrossContext.
    let refused = home.act(MAIN, |tx| tx.delete(target));
    assert!(
        matches!(
            refused,
            Err(Error::Law {
                law: GraphBreach::CrossContext,
                ..
            })
        ),
        "deleting referenced target must refuse with CrossContext, got {refused:?}"
    );

    // Direct move of referenced target to another partition refuses with CrossContext.
    let moved = home.act(MAIN, |tx| tx.move_scope(target, SOUTH));
    assert!(
        matches!(
            moved,
            Err(Error::Law {
                law: GraphBreach::CrossContext,
                ..
            })
        ),
        "moving referenced target to another scope must refuse with CrossContext, got {moved:?}"
    );

    // Retargeting the referrer away from target removes its reverse-ref and allows delete.
    home.act(MAIN, |tx| tx.put(referrer, REF, vec![Value::Entity(other)]))
        .unwrap();
    home.act(MAIN, |tx| tx.delete(target)).unwrap();

    // Three-way merge landing a reference must also populate reverse-refs.
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(branch, |tx| {
        let holder = tx.create(NODE, cluster_of(NORTH), NORTH)?;
        tx.put(holder, REF, vec![Value::Entity(other)])
    })
    .unwrap();
    home.act(MAIN, |tx| tx.create(NODE, cluster_of(NORTH), NORTH))
        .unwrap();
    home.merge_branch(MAIN, branch, &MergeOptions::default(), None)
        .unwrap();
    let refused_after_merge = home.act(MAIN, |tx| tx.delete(other));
    assert!(
        matches!(
            refused_after_merge,
            Err(Error::Law {
                law: GraphBreach::CrossContext,
                ..
            })
        ),
        "merged isolated reference must block target deletion, got {refused_after_merge:?}"
    );
}

#[test]
fn deleting_one_entity_in_ten_thousand_with_isolated_aspect_avoids_branch_scan() {
    let measure = |count: usize| {
        let home = open_isolated();
        let (target, _) = populate(&home, count);
        let timer = SystemClock::default();
        let start = timer.monotonic();
        home.act(MAIN, |tx| tx.delete(target)).unwrap();
        timer.monotonic().saturating_duration_since(start)
    };
    let _ = measure(100);
    let small = measure(500);
    let large = measure(10_000);
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    assert!(
        ratio < 5.0,
        "20x branch size (500 -> 10,000) delete with isolated aspect should stay O(log N), got ratio {ratio:.2}x (small={small:?}, large={large:?})"
    );
}
