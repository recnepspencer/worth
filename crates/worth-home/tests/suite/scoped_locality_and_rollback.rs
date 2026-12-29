//! Partition-scoped invariant locality, single-table rank fencing,
//! and stage-record bulk scope-move rollback.

use worth_authz::{FieldPolicy, RebacPolicy, RelationKind};
use worth_home::Home;
use worth_id::{SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    cluster_of, AspectDecl, ConflictReason, DerivedDecl, DerivedOutput, Error, InvariantDecl,
    InvariantRefusal, InvariantScope, Schema, UniqueDecl, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, GraphBreach, GraphLaw, SystemClock, Value};

use super::fixture::{clock, config, text};

const ITEM: TableId = TableId::new(10);
const NOTE: TableId = TableId::new(11);
const OWNER: TableId = TableId::new(12);
const CHILD: TableId = TableId::new(13);

const AMOUNT: SchemaAspectId = SchemaAspectId::new(1);
const TAG: SchemaAspectId = SchemaAspectId::new(2);
const STEP_RANK: SchemaAspectId = SchemaAspectId::new(3);
const STEP_SUM: SchemaAspectId = SchemaAspectId::new(4);
const NOTE_BODY: SchemaAspectId = SchemaAspectId::new(5);
const UNIQUE_CODE: SchemaAspectId = SchemaAspectId::new(6);
const CHILD_VAL: SchemaAspectId = SchemaAspectId::new(7);
const ITEM_OWNER: SchemaAspectId = SchemaAspectId::new(8);
const CHILD_OF: u32 = 41;
const NOTE_OF: u32 = 42;

const SCOPE_A: ScopeKey = ScopeKey::__from_raw_storage(1);
const SCOPE_B: ScopeKey = ScopeKey::__from_raw_storage(2);

fn open_home(schema: Schema) -> Home {
    let disk = RamDisk::new();
    Home::open(RamMedia::new(&disk), schema, config(&clock()))
        .unwrap()
        .0
}

fn bounded_sum(rows: &[worth_relational::ScopedRow]) -> Result<(), InvariantRefusal> {
    let total: i64 = rows
        .iter()
        .filter_map(|r| match r.aspects[0].as_deref() {
            Some([Value::Int(v)]) => Some(*v),
            _ => None,
        })
        .sum();
    if total > 100 {
        return Err(InvariantRefusal("partition limit exceeded".into()));
    }
    Ok(())
}

#[test]
fn partition_scoped_invariant_does_not_conflict_across_partitions() {
    let schema = Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::field(AMOUNT, ITEM, FieldPolicy::Open))
        .invariant(InvariantDecl::new(
            ("partition sum bounded", ITEM),
            &[AMOUNT],
            |changed| Ok(InvariantScope::Partition(changed.scope)),
            |_, rows, _| bounded_sum(rows),
        ))
        .build()
        .unwrap();
    let home = open_home(schema);
    let a1 = home
        .act(MAIN, |tx| {
            let a1 = tx.create(ITEM, cluster_of(SCOPE_A), SCOPE_A)?;
            tx.put(a1, AMOUNT, vec![Value::Int(40)])?;
            let b1 = tx.create(ITEM, cluster_of(SCOPE_B), SCOPE_B)?;
            tx.put(b1, AMOUNT, vec![Value::Int(40)])?;
            Ok(a1)
        })
        .unwrap()
        .0;

    // Concurrent edit in SCOPE_A and create in SCOPE_B must both commit cleanly.
    let mut tx_a = home.begin(MAIN, None).unwrap();
    let mut tx_b = home.begin(MAIN, None).unwrap();

    let b2 = tx_b.create(ITEM, cluster_of(SCOPE_B), SCOPE_B).unwrap();
    tx_b.put(b2, AMOUNT, vec![Value::Int(50)]).unwrap();
    home.commit(tx_b).into_result().unwrap();

    tx_a.put(a1, AMOUNT, vec![Value::Int(55)]).unwrap();
    home.commit(tx_a)
        .into_result()
        .expect("partition-scoped invariant in SCOPE_A must not conflict with SCOPE_B writes");

    // Same-partition violation must still be refused.
    let refused = home.act(MAIN, |tx| {
        let a2 = tx.create(ITEM, cluster_of(SCOPE_A), SCOPE_A)?;
        tx.put(a2, AMOUNT, vec![Value::Int(60)])
    });
    assert!(
        matches!(refused, Err(Error::RuleViolated { .. })),
        "partition-scoped invariant must refuse sum > 100 in SCOPE_A, got {refused:?}"
    );
}

#[test]
fn partition_scoped_invariant_enforces_noncanonical_cluster_placements() {
    let schema = Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::field(AMOUNT, ITEM, FieldPolicy::Open))
        .invariant(InvariantDecl::new(
            ("partition sum bounded", ITEM),
            &[AMOUNT],
            |changed| Ok(InvariantScope::Partition(changed.scope)),
            |_, rows, _| bounded_sum(rows),
        ))
        .build()
        .unwrap();
    let home = open_home(schema);
    // SCOPE_A has raw value 1 (canonical cluster 1); explicitly place in noncanonical cluster 0.
    home.act(MAIN, |tx| {
        let a1 = tx.create(ITEM, 0, SCOPE_A)?;
        tx.put(a1, AMOUNT, vec![Value::Int(60)])
    })
    .unwrap();
    let refused = home.act(MAIN, |tx| {
        let a2 = tx.create(ITEM, 0, SCOPE_A)?;
        tx.put(a2, AMOUNT, vec![Value::Int(60)])
    });
    assert!(
        matches!(refused, Err(Error::RuleViolated { .. })),
        "noncanonical-cluster rows in SCOPE_A must be enforced by partition invariant, got {refused:?}"
    );
    // Concurrent canonical and noncanonical writes in the same partition must not bypass the cap.
    let mut tx_canon = home.begin(MAIN, None).unwrap();
    let mut tx_noncanon = home.begin(MAIN, None).unwrap();
    let c = tx_canon.create(ITEM, cluster_of(SCOPE_A), SCOPE_A).unwrap();
    tx_canon.put(c, AMOUNT, vec![Value::Int(30)]).unwrap();
    let n = tx_noncanon.create(ITEM, 0, SCOPE_A).unwrap();
    tx_noncanon.put(n, AMOUNT, vec![Value::Int(30)]).unwrap();
    home.commit(tx_noncanon).into_result().unwrap();
    let second = home.commit(tx_canon).into_result();
    assert!(
        matches!(
            second,
            Err(Error::RuleViolated { .. } | Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "concurrent canonical/noncanonical partition writes exceeding cap must refuse or conflict, got {second:?}"
    );
}

#[test]
fn partition_scoped_invariant_still_checks_identity_clustered_class_members() {
    let schema = Schema::builder()
        .table(OWNER)
        .table(CHILD)
        .aspect(AspectDecl::field(CHILD_VAL, CHILD, FieldPolicy::Open))
        .relation(
            worth_relational::RelationDecl::new(CHILD_OF, CHILD, OWNER).laws(&[
                GraphLaw::Cardinality {
                    max_out: Some(1),
                    max_in: None,
                },
                GraphLaw::SamePartition,
            ]),
        )
        .disclosed_with(CHILD, OWNER, CHILD_OF)
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(CHILD_OF)))
        .invariant(InvariantDecl::new(
            ("class partition sum", CHILD),
            &[CHILD_VAL],
            |changed| Ok(InvariantScope::Partition(changed.scope)),
            |_, rows, _| bounded_sum(rows),
        ))
        .build()
        .unwrap();
    let home = open_home(schema);
    home.act(MAIN, |tx| {
        let o1 = tx.create_owner(OWNER, SCOPE_A)?;
        let c1 = tx.create_child(CHILD, o1)?;
        tx.put(c1, CHILD_VAL, vec![Value::Int(60)])?;
        Ok(())
    })
    .unwrap();
    // A second owner in SCOPE_A has its own identity cluster; its child must
    // still be summed with the first owner's child in SCOPE_A.
    let refused = home.act(MAIN, |tx| {
        let o2 = tx.create_owner(OWNER, SCOPE_A)?;
        let c2 = tx.create_child(CHILD, o2)?;
        tx.put(c2, CHILD_VAL, vec![Value::Int(50)])
    });
    assert!(
        matches!(refused, Err(Error::RuleViolated { .. })),
        "identity-clustered class members across owners in SCOPE_A must be checked together, got {refused:?}"
    );
}

#[test]
fn ranked_producer_earlier_fence_does_not_conflict_with_sibling_table() {
    let (rank_aspect, rank_decl) = DerivedDecl::rank_index(ITEM, STEP_RANK, FieldPolicy::Open);
    let child_laws = [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
    ];
    let schema = Schema::builder()
        .table(OWNER)
        .table(ITEM)
        .table(NOTE)
        .aspect(AspectDecl::field(ITEM_OWNER, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(STEP_RANK, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(AMOUNT, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(STEP_SUM, ITEM, FieldPolicy::Open))
        .aspect(rank_aspect)
        .aspect(AspectDecl::field(NOTE_BODY, NOTE, FieldPolicy::Open))
        .relation(worth_relational::RelationDecl::new(CHILD_OF, ITEM, OWNER).laws(&child_laws))
        .relation(worth_relational::RelationDecl::new(NOTE_OF, NOTE, OWNER).laws(&child_laws))
        .disclosed_with(ITEM, OWNER, CHILD_OF)
        .disclosed_with(NOTE, OWNER, NOTE_OF)
        .policy(
            RebacPolicy::new()
                .inherit_through(RelationKind::new(CHILD_OF))
                .inherit_through(RelationKind::new(NOTE_OF)),
        )
        .derived(rank_decl.footprint(STEP_RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .derived(
            DerivedDecl::tracked(STEP_SUM, |reads, subject| {
                let earlier = reads.earlier()?;
                let mut sum = match reads.get(subject, AMOUNT)?.as_deref() {
                    Some([Value::Int(v)]) => *v,
                    _ => 0,
                };
                for id in earlier {
                    if let Some([Value::Int(v)]) = reads.get(id, AMOUNT)?.as_deref() {
                        sum += *v;
                    }
                }
                Ok(DerivedOutput::Inline(vec![Value::Int(sum)]))
            })
            .ranked_auto(STEP_RANK, ITEM_OWNER, &[], &[]),
        )
        .build()
        .unwrap();
    let home = open_home(schema);
    let (owner, s2) = home
        .act(MAIN, |tx| {
            let owner = tx.create_owner(OWNER, SCOPE_A)?;
            let s1 = tx.create_child(ITEM, owner)?;
            tx.put(s1, ITEM_OWNER, vec![Value::Entity(owner)])?;
            tx.put(s1, STEP_RANK, vec![Value::UInt(1)])?;
            tx.put(s1, AMOUNT, vec![Value::Int(10)])?;
            let s2 = tx.create_child(ITEM, owner)?;
            tx.put(s2, ITEM_OWNER, vec![Value::Entity(owner)])?;
            tx.put(s2, STEP_RANK, vec![Value::UInt(2)])?;
            tx.put(s2, AMOUNT, vec![Value::Int(20)])?;
            Ok((owner, s2))
        })
        .unwrap()
        .0;

    // Concurrent insert into sibling child table NOTE in the SAME owner cluster must NOT conflict!
    let mut tx_ranked = home.begin(MAIN, None).unwrap();
    let mut tx_note = home.begin(MAIN, None).unwrap();

    let note = tx_note.create_child(NOTE, owner).unwrap();
    tx_note
        .put(note, NOTE_BODY, vec![text("unrelated")])
        .unwrap();
    home.commit(tx_note).into_result().unwrap();

    tx_ranked.put(s2, AMOUNT, vec![Value::Int(25)]).unwrap();
    home.commit(tx_ranked).into_result().expect(
        "rank fence on ITEM must not conflict with sibling NOTE insert in the same cluster",
    );

    // Safety check: concurrent insert into ITEM at an earlier rank with delta 0
    // leaves s2's STEP_SUM unchanged so only the ITEM rank range fence catches it.
    let mut tx_ranked2 = home.begin(MAIN, None).unwrap();
    let mut tx_step = home.begin(MAIN, None).unwrap();

    let s0 = tx_step.create_child(ITEM, owner).unwrap();
    tx_step
        .put(s0, ITEM_OWNER, vec![Value::Entity(owner)])
        .unwrap();
    tx_step.put(s0, STEP_RANK, vec![Value::UInt(0)]).unwrap();
    tx_step.put(s0, AMOUNT, vec![Value::Int(0)]).unwrap();
    home.commit(tx_step).into_result().unwrap();

    tx_ranked2.put(s2, AMOUNT, vec![Value::Int(30)]).unwrap();
    let conflict = home.commit(tx_ranked2).into_result();
    assert!(
        matches!(
            conflict,
            Err(Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "concurrent insert into ITEM must conflict with earlier() rank fence, got {conflict:?}"
    );
}

#[test]
fn failed_bulk_scope_move_rolls_back_cleanly_without_quadratic_cloning() {
    let schema = Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::field(UNIQUE_CODE, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAG, ITEM, FieldPolicy::Open))
        .unique(UniqueDecl::new(UNIQUE_CODE, 0))
        .build()
        .unwrap();

    let run_bulk = |count: usize| {
        let home = open_home(schema.clone());
        let (items, dup_a) = home
            .act(MAIN, |tx| {
                let dup_b = tx.create(ITEM, cluster_of(SCOPE_B), SCOPE_B)?;
                tx.put(dup_b, UNIQUE_CODE, vec![text("COLLIDE")])?;
                let mut ids = Vec::with_capacity(count);
                for i in 0..count {
                    let id = tx.create(ITEM, cluster_of(SCOPE_A), SCOPE_A)?;
                    tx.put(id, UNIQUE_CODE, vec![text(&format!("k-{i}"))])?;
                    tx.put(id, TAG, vec![Value::Int(i as i64)])?;
                    ids.push(id);
                }
                let dup_a = tx.create(ITEM, cluster_of(SCOPE_A), SCOPE_A)?;
                tx.put(dup_a, UNIQUE_CODE, vec![text("COLLIDE")])?;
                tx.put(dup_a, TAG, vec![Value::Int(999)])?;
                Ok((ids, dup_a))
            })
            .unwrap()
            .0;

        let timer = SystemClock::default();
        let start = timer.monotonic();
        home.act(MAIN, |tx| {
            for &id in &items {
                tx.move_scope(id, SCOPE_B)?;
            }
            let err = tx.move_scope(dup_a, SCOPE_B);
            assert!(
                matches!(
                    err,
                    Err(Error::Law {
                        law: GraphBreach::Uniqueness,
                        ..
                    })
                ),
                "got {err:?}"
            );
            // Verify failed move rolled back cleanly: dup_a stays in SCOPE_A with intact data.
            assert_eq!(tx.scope_of(dup_a)?, Some(SCOPE_A));
            assert_eq!(tx.get(dup_a, TAG)?, Some(vec![Value::Int(999)]));
            assert_eq!(tx.get(dup_a, UNIQUE_CODE)?, Some(vec![text("COLLIDE")]));
            Ok(())
        })
        .unwrap();
        let elapsed = timer.monotonic().saturating_duration_since(start);

        // Verify all prior moves committed in SCOPE_B and dup_a remained in SCOPE_A.
        let mut check = home.begin(MAIN, None).unwrap();
        assert_eq!(check.scope_of(dup_a).unwrap(), Some(SCOPE_A));
        assert_eq!(check.get(dup_a, TAG).unwrap(), Some(vec![Value::Int(999)]));
        assert_eq!(check.scope_of(items[0]).unwrap(), Some(SCOPE_B));
        assert_eq!(check.scope_of(items[count - 1]).unwrap(), Some(SCOPE_B));
        elapsed
    };

    let _ = run_bulk(20);
    let small = run_bulk(100);
    let large = run_bulk(1_000);
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    assert!(
        ratio < 25.0,
        "10x bulk scope moves (100 -> 1,000) must not scale quadratically (~100x), got ratio {ratio:.2}x (small={small:?}, large={large:?})"
    );
}
