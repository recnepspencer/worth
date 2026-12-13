//! Regression suite for cold derived transitions: concurrent refreshed ranges,
//! undo + fast-forward revision stamps, cold early-cutoff during parent
//! retraction, and disclosed merge previews that expand cold dependencies.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use worth_authz::{Ability, FieldPolicy, RebacPolicy};
use worth_id::{SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, CommitOutcome, ConflictReason, DerivedDecl, DerivedOutput, DurabilityPolicy, Error,
    ForkNote, MergeOptions, RelationDecl, Resolutions, Schema, WalkDirection, MAIN,
};
use worth_store::RamDisk;
use worth_value::{InlineBytes, Value};

use super::{
    classes::Class,
    fixture::{admit, clock, open, principal, SCOPE},
};

const GROUP: Class = Class {
    owner: TableId::new(71),
    child: TableId::new(72),
    via: 51,
};
const PARENT: TableId = TableId::new(73);
const EMITTED: TableId = TableId::new(74);
const LINK: u32 = 52;

const FIELD_X: SchemaAspectId = SchemaAspectId::new(1);
const OUT_A: SchemaAspectId = SchemaAspectId::new(2);
const OUT_B: SchemaAspectId = SchemaAspectId::new(3);
const BALANCE: SchemaAspectId = SchemaAspectId::new(4);
const BAND: SchemaAspectId = SchemaAspectId::new(5);
const ALERT: SchemaAspectId = SchemaAspectId::new(6);
const EMIT_OUT: SchemaAspectId = SchemaAspectId::new(7);
const CHILD_VAL: SchemaAspectId = SchemaAspectId::new(8);
const CHILD_OUT: SchemaAspectId = SchemaAspectId::new(9);
const RANK: SchemaAspectId = SchemaAspectId::new(10);
const PICK: SchemaAspectId = SchemaAspectId::new(11);
const TOTAL: SchemaAspectId = SchemaAspectId::new(12);

#[test]
fn a_concurrent_write_into_a_refreshed_range_does_not_corrupt_cold_parts() {
    let open_f = FieldPolicy::Open;
    let builder = Schema::builder()
        .table(GROUP.owner)
        .table(GROUP.child)
        .policy(GROUP.inherited(RebacPolicy::new()));
    let schema = GROUP
        .declare(builder)
        .relation(RelationDecl::new(LINK, GROUP.child, GROUP.owner))
        .aspect(AspectDecl::field(FIELD_X, GROUP.child, open_f))
        .aspect(AspectDecl::field(OUT_A, GROUP.owner, open_f))
        .aspect(AspectDecl::field(OUT_B, GROUP.child, open_f))
        .derived(DerivedDecl::tracked(OUT_A, |r, id| {
            let mut sum = 0;
            r.scan_cluster(id.slot(), FIELD_X, |_, fields| {
                if let [Value::Int(v)] = fields {
                    sum += *v;
                }
            })?;
            Ok(DerivedOutput::Inline(vec![Value::Int(sum)]))
        }))
        .derived(DerivedDecl::tracked(OUT_B, |r, id| {
            let links = r.neighbors(LINK, WalkDirection::Out, id)?;
            Ok(DerivedOutput::Inline(vec![Value::Int(links.len() as i64)]))
        }))
        .build()
        .unwrap();

    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema, &clock);
    let ((e1, e2), _) = home
        .act(MAIN, |tx| {
            let e1 = GROUP.owner_of(1);
            tx.insert(e1, 1, SCOPE)?;
            let e2 = GROUP.create(tx, 1, SCOPE)?;
            tx.put(e2, FIELD_X, vec![Value::Int(10)])?;
            Ok((e1, e2))
        })
        .unwrap();
    home.checkpoint().unwrap();

    let mut tx1 = home.begin(MAIN, None).unwrap();
    let mut tx2 = home.begin(MAIN, None).unwrap();

    let e3 = GROUP.create(&mut tx1, 1, SCOPE).unwrap();
    tx1.put(e3, FIELD_X, vec![Value::Int(5)]).unwrap();
    tx2.relate(LINK, e2, e1).unwrap();

    assert!(home.commit(tx1).is_committed());
    match home.commit(tx2) {
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged)) => {}
        other => panic!("expected ReadSetChanged on refreshed-range race, got {other:?}"),
    }

    // Retry cleanly on the new head and verify ColdParts stays sound across cold edits.
    home.act(MAIN, |tx| tx.relate(LINK, e2, e1)).unwrap();
    home.act(MAIN, |tx| tx.put(e3, FIELD_X, vec![Value::Int(7)]))
        .unwrap();
    let sum = home.begin(MAIN, None).unwrap().get(e1, OUT_A).unwrap();
    assert_eq!(sum, Some(vec![Value::Int(17)]));
}

fn doubled_schema() -> Schema {
    let open_f = FieldPolicy::Open;
    Schema::builder()
        .table(PARENT)
        .aspect(AspectDecl::field(FIELD_X, PARENT, open_f))
        .aspect(AspectDecl::field(OUT_A, PARENT, open_f))
        .derived(DerivedDecl::tracked(OUT_A, |r, id| {
            let Some(fields) = r.get(id, FIELD_X)? else {
                return Ok(DerivedOutput::Absent);
            };
            let [Value::Int(v)] = fields.as_ref() else {
                panic!("integer");
            };
            Ok(DerivedOutput::Inline(vec![Value::Int(v * 2)]))
        }))
        .build()
        .unwrap()
}

#[test]
fn undo_followed_by_fast_forward_leaves_the_target_branch_writable() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, doubled_schema(), &clock);
    let (item, _) = home
        .act(MAIN, |tx| {
            let id = tx.create(PARENT, 0, SCOPE)?;
            tx.put(id, FIELD_X, vec![Value::Int(1)])?;
            Ok(id)
        })
        .unwrap();
    let feature = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(feature, |tx| tx.put(item, FIELD_X, vec![Value::Int(2)]))
        .unwrap();
    home.act(feature, |tx| tx.put(item, FIELD_X, vec![Value::Int(3)]))
        .unwrap();
    home.undo(feature, None).unwrap();

    home.merge_branch(MAIN, feature, &MergeOptions::default(), None)
        .unwrap();
    home.act(MAIN, |tx| tx.put(item, FIELD_X, vec![Value::Int(4)]))
        .unwrap();
    let doubled = home.begin(MAIN, None).unwrap().get(item, OUT_A).unwrap();
    assert_eq!(doubled, Some(vec![Value::Int(8)]));
}

#[test]
fn retracting_an_emitting_parent_on_a_cold_head_preserves_early_cutoff() {
    let alert_calls = Arc::new(AtomicUsize::new(0));
    let observed = alert_calls.clone();
    let open_f = FieldPolicy::Open;
    let schema = Schema::builder()
        .table(PARENT)
        .table(EMITTED)
        .table(GROUP.owner)
        .aspect(AspectDecl::field(EMIT_OUT, PARENT, open_f))
        .aspect(AspectDecl::field(CHILD_VAL, EMITTED, open_f))
        .aspect(AspectDecl::field(CHILD_OUT, EMITTED, open_f))
        .aspect(AspectDecl::field(BALANCE, GROUP.owner, open_f))
        .aspect(AspectDecl::field(BAND, GROUP.owner, open_f))
        .aspect(AspectDecl::field(ALERT, GROUP.owner, open_f))
        .derived(
            DerivedDecl::tracked(EMIT_OUT, |r, _| {
                r.emit(
                    EMITTED,
                    InlineBytes::default(),
                    vec![(CHILD_VAL, vec![Value::Int(1)])],
                )?;
                Ok(DerivedOutput::Inline(vec![Value::Int(1)]))
            })
            .emits(EMITTED),
        )
        .derived(DerivedDecl::tracked(CHILD_OUT, |r, id| {
            let v = r.get(id, CHILD_VAL)?.map(|c| c.to_vec());
            Ok(v.map_or(DerivedOutput::Absent, DerivedOutput::Inline))
        }))
        .derived(DerivedDecl::tracked(BAND, |r, id| {
            let Some(fields) = r.get(id, BALANCE)? else {
                return Ok(DerivedOutput::Absent);
            };
            let [Value::Int(v)] = fields.as_ref() else {
                panic!("integer");
            };
            Ok(DerivedOutput::Inline(vec![Value::Int(v / 1000)]))
        }))
        .derived(DerivedDecl::tracked(ALERT, move |r, id| {
            observed.fetch_add(1, Ordering::SeqCst);
            let Some(fields) = r.get(id, BAND)? else {
                return Ok(DerivedOutput::Absent);
            };
            let [Value::Int(b)] = fields.as_ref() else {
                panic!("integer");
            };
            Ok(DerivedOutput::Inline(vec![Value::Int(i64::from(*b < 1))]))
        }))
        .build()
        .unwrap();

    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema, &clock);
    let ((parent, account), _) = home
        .act(MAIN, |tx| {
            let parent = tx.create(PARENT, 0, SCOPE)?;
            let account = tx.create(GROUP.owner, 0, SCOPE)?;
            tx.put(account, BALANCE, vec![Value::Int(2500)])?;
            Ok((parent, account))
        })
        .unwrap();
    home.checkpoint().unwrap();
    alert_calls.store(0, Ordering::SeqCst);

    let (_, receipt) = home
        .act(MAIN, |tx| {
            tx.delete(parent)?;
            tx.put(account, BALANCE, vec![Value::Int(2501)])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(alert_calls.load(Ordering::SeqCst), 0);
    assert!(receipt.derived().cut_off > 0);
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(account, ALERT).unwrap(),
        Some(vec![Value::Int(0)])
    );
}

#[test]
fn a_cold_disclosed_merge_preview_expanding_dynamic_inputs_hides_withheld_rank_collisions() {
    let open_f = FieldPolicy::Open;
    let hidden_scope = ScopeKey::new(9);
    let (rank_aspect, rank_decl) = DerivedDecl::rank_index(GROUP.child, RANK, open_f);
    let builder = Schema::builder()
        .table(GROUP.owner)
        .table(GROUP.child)
        .policy(GROUP.inherited(RebacPolicy::new()));
    let schema = GROUP
        .declare(builder)
        .aspect(AspectDecl::field(RANK, GROUP.child, open_f))
        .aspect(AspectDecl::field(FIELD_X, GROUP.child, open_f))
        .aspect(AspectDecl::field(PICK, GROUP.child, open_f))
        .aspect(AspectDecl::field(TOTAL, GROUP.child, open_f))
        .aspect(rank_aspect)
        .derived(rank_decl)
        .derived(DerivedDecl::tracked(TOTAL, |r, id| {
            let cell = match r.follow(id, PICK, 0)? {
                Some(other) => r.get(other, TOTAL)?,
                None => r.get(id, FIELD_X)?,
            };
            Ok(cell.map_or(DerivedOutput::Absent, |v| DerivedOutput::Inline(v.to_vec())))
        }))
        .build()
        .unwrap();

    let run = |with_main_hidden: bool| -> usize {
        let disk = RamDisk::new();
        let clock = clock();
        let home = open(&disk, schema.clone(), &clock);
        let reader_p = principal(40);
        admit(&home, reader_p, SCOPE, &[Ability::Read]);
        let ((old, new_item, reader), _) = home
            .act(MAIN, |tx| {
                let owner = GROUP.owner_of(1);
                tx.insert(owner, 1, SCOPE)?;
                let hidden_owner = GROUP.owner_of(2);
                tx.insert(hidden_owner, 2, hidden_scope)?;
                let old = GROUP.create(tx, 1, SCOPE)?;
                let new_item = GROUP.create(tx, 1, SCOPE)?;
                let reader = GROUP.create(tx, 1, SCOPE)?;
                tx.put(old, RANK, vec![Value::UInt(1)])?;
                tx.put(old, FIELD_X, vec![Value::Int(10)])?;
                tx.put(new_item, RANK, vec![Value::UInt(2)])?;
                tx.put(new_item, FIELD_X, vec![Value::Int(20)])?;
                tx.put(reader, RANK, vec![Value::UInt(3)])?;
                tx.put(reader, PICK, vec![Value::Entity(old)])?;
                for i in 10..22u64 {
                    let extra = GROUP.create(tx, 1, SCOPE)?;
                    tx.put(extra, RANK, vec![Value::UInt(i)])?;
                    tx.put(extra, FIELD_X, vec![Value::Int(1)])?;
                }
                Ok((old, new_item, reader))
            })
            .unwrap();
        let _ = old;
        let feature = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        if with_main_hidden {
            home.act(MAIN, |tx| {
                let h1 = GROUP.create(tx, 2, hidden_scope)?;
                tx.put(h1, RANK, vec![Value::UInt(5)])?;
                Ok(())
            })
            .unwrap();
        }
        home.act(feature, |tx| {
            let h2 = GROUP.create(tx, 2, hidden_scope)?;
            tx.put(h2, RANK, vec![Value::UInt(5)])?;
            tx.put(reader, PICK, vec![Value::Entity(new_item)])?;
            Ok(())
        })
        .unwrap();
        home.checkpoint().unwrap();

        let (review, _) = home
            .review_merge(
                (MAIN, feature),
                &Resolutions::new(),
                (reader_p.into(), reader_p),
            )
            .expect("disclosed cold preview must not leak withheld rank collision");
        review.preview.conflicts.len()
    };

    assert_eq!(run(true), run(false));
}

#[test]
fn overwriting_a_cluster_scanning_derived_field_after_slot_reuse_recomputes_cleanly() {
    let open_f = FieldPolicy::Open;
    let builder = Schema::builder()
        .table(GROUP.owner)
        .table(GROUP.child)
        .policy(GROUP.inherited(RebacPolicy::new()));
    let schema = GROUP
        .declare(builder)
        .aspect(AspectDecl::field(FIELD_X, GROUP.child, open_f))
        .aspect(AspectDecl::field(OUT_A, GROUP.owner, open_f))
        .derived(DerivedDecl::tracked(OUT_A, |r, id| {
            let mut sum = 0;
            r.scan_cluster(id.slot(), FIELD_X, |_, fields| {
                if let [Value::Int(v)] = fields {
                    sum += *v;
                }
            })?;
            Ok(DerivedOutput::Inline(vec![Value::Int(sum)]))
        }))
        .build()
        .unwrap();

    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema, &clock);
    let ((e0, e1), _) = home
        .act(MAIN, |tx| {
            let e0 = GROUP.owner_of(1);
            tx.insert(e0, 1, SCOPE)?;
            let e1 = GROUP.owner_of(2);
            tx.insert(e1, 2, SCOPE)?;
            let c1 = GROUP.create(tx, 2, SCOPE)?;
            tx.put(c1, FIELD_X, vec![Value::Int(10)])?;
            Ok((e0, e1))
        })
        .unwrap();
    home.act(MAIN, |tx| tx.delete(e0)).unwrap();
    home.act(MAIN, |tx| tx.put(e1, OUT_A, vec![Value::Int(999)]))
        .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(e1, OUT_A).unwrap(),
        Some(vec![Value::Int(10)])
    );
}

#[test]
fn an_empty_gesture_after_history_move_never_leaves_derived_outputs_stale() {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, doubled_schema(), &clock);
    let (item, _) = home
        .act(MAIN, |tx| {
            let id = tx.create(PARENT, 0, SCOPE)?;
            tx.put(id, FIELD_X, vec![Value::Int(2)])?;
            Ok(id)
        })
        .unwrap();
    let gesture = home.begin_gesture(MAIN).unwrap();
    home.adopt_gesture(gesture, None, None).unwrap();
    home.act(MAIN, |tx| tx.put(item, FIELD_X, vec![Value::Int(50)]))
        .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(item, OUT_A).unwrap(),
        Some(vec![Value::Int(100)])
    );
}
