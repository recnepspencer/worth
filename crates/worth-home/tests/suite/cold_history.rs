//! The page identity of a retained view changes only within its own store.
//! Exercise the real commit, checkpoint and disclosure paths together.

use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy};
use worth_home::{Home, HomeConfig};
use worth_id::{EntityId, HomeId};
use worth_relational::{AspectDecl, ReadView, Schema, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::{admit, clock, config, label, principal, text, LABEL, NODE, SCOPE};
use super::gates::{spawn, Gate, Gated, GatedMedia};

fn populated(gate: &Arc<Gate>, count: usize, rank: i64) -> (Home, EntityId, ReadView) {
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open; 2]))
        .build()
        .unwrap();
    let media = GatedMedia::new(&RamDisk::new(), Gated::PageWrite, gate);
    let home = Home::open_shared(media, schema, config(&clock()))
        .unwrap()
        .0;
    admit(&home, principal(1), SCOPE, &[Ability::Read]);
    let id = home
        .act(MAIN, |tx| {
            let id = label(tx, "target", rank);
            for _ in 1..count {
                label(tx, "other", 0);
            }
            Ok(id)
        })
        .unwrap()
        .0;
    let view = home.view(MAIN, principal(1), None).unwrap();
    (home, id, view)
}

fn change(home: &Home, id: EntityId, rank: i64) -> ReadView {
    home.act(MAIN, |tx| {
        tx.put(id, LABEL, vec![text("target"), Value::Int(rank)])
    })
    .unwrap();
    home.view(MAIN, principal(1), None).unwrap()
}

fn diff(old: &ReadView, new: &ReadView, id: EntityId, rank: i64) -> u64 {
    let start = new.nodes_entered();
    let rows = new.diff_from(old).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!((row.entity, row.aspect), (id, LABEL));
    assert_eq!(
        row.before.as_ref().unwrap().fields()[1].value(),
        Some(&Value::Int(1))
    );
    assert_eq!(
        row.after.as_ref().unwrap().fields()[1].value(),
        Some(&Value::Int(rank))
    );
    new.nodes_entered() - start
}

#[test]
fn equal_page_numbers_in_independent_homes_never_hide_a_change() {
    let (left, id, old) = populated(&Arc::default(), 1, 1);
    let (right, other, new) = populated(&Arc::default(), 1, 2);
    assert_eq!(id, other);
    diff(&old, &new, id, 2);
    left.checkpoint().unwrap();
    right.checkpoint().unwrap();
    diff(&old, &new, id, 2);
}

#[test]
fn a_fork_does_not_evict_the_source_but_its_own_checkpoint_does() {
    let (home, id, old) = populated(&Arc::default(), 128, 1);
    let original = old.get(id, LABEL).unwrap().unwrap();
    let target = Arc::new(RamMedia::new(&RamDisk::new()));
    let config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock());
    home.environment_fork(target, config).unwrap();
    let loads = home.tree_loads().unwrap();
    assert_eq!(old.get(id, LABEL).unwrap().unwrap(), original);
    assert_eq!(home.tree_loads().unwrap(), loads);

    home.checkpoint().unwrap();
    let loads = home.tree_loads().unwrap();
    assert_eq!(old.get(id, LABEL).unwrap().unwrap(), original);
    assert!(
        home.tree_loads().unwrap() > loads,
        "old view still holds its dirty root"
    );
    for rank in 2..=3 {
        let current = change(&home, id, rank);
        home.checkpoint().unwrap();
        assert_eq!(old.get(id, LABEL).unwrap().unwrap(), original);
        diff(&old, &current, id, rank);
    }
}

#[test]
fn a_concurrent_edit_keeps_shared_paths_across_both_checkpoints() {
    for count in [128, 1_280, 12_800] {
        let gate = Arc::new(Gate::default());
        let (home, id, old) = populated(&gate, count, 1);
        gate.arm();
        let checkpoint = {
            let home = home.clone();
            spawn(move || home.checkpoint())
        };
        gate.await_parked();
        let new = change(&home, id, 2);
        let resident = diff(&old, &new, id, 2);
        gate.release();
        checkpoint
            .finish("checkpoint with a concurrent edit")
            .unwrap();
        let mixed = diff(&old, &new, id, 2);
        home.checkpoint().unwrap();
        let cold = diff(&old, &new, id, 2);
        let rows = old.row_entries();
        assert!(resident > 0 && resident <= 2 * u64::from(rows.ilog2()));
        assert_eq!((mixed, cold), (resident, resident), "rows={rows}");
    }
}

#[test]
fn one_edge_diff_skips_unrelated_subtrees_after_checkpoint() {
    use super::fixture::{open, LINK};
    use worth_relational::{EdgeChangeKind, EdgeDiff, RelationDecl};

    let measure = |count| {
        let schema = Schema::builder()
            .table(NODE)
            .relation(RelationDecl::new(LINK, NODE, NODE))
            .build()
            .unwrap();
        let home = open(&RamDisk::new(), schema, &clock());
        let reader = principal(1);
        admit(&home, reader, SCOPE, &[Ability::Read]);
        let ((from, to), _) = home
            .act(MAIN, |tx| {
                let from = tx.create(NODE, 0, SCOPE)?;
                let to = tx.create(NODE, 0, SCOPE)?;
                for _ in 0..count {
                    let other = tx.create(NODE, 0, SCOPE)?;
                    tx.relate(LINK, other, other)?;
                }
                Ok((from, to))
            })
            .unwrap();
        let old = home.view(MAIN, reader, None).unwrap();
        home.act(MAIN, |tx| tx.relate(LINK, from, to)).unwrap();
        let new = home.view(MAIN, reader, None).unwrap();
        assert_eq!(old.posture().unwrap(), new.posture().unwrap());
        assert_eq!(old.relation_epoch(), new.relation_epoch());
        home.checkpoint().unwrap();
        let start = home.tree_loads().unwrap();
        assert_eq!(
            new.edge_diff_from(&old).unwrap(),
            [EdgeDiff {
                kind: LINK,
                from,
                to,
                change: EdgeChangeKind::Added,
            }]
        );
        let loads = home.tree_loads().unwrap() - start;
        let entered = new.nodes_entered();
        assert!(entered > 0 && entered <= 4 * u64::from(new.row_entries().ilog2()));
        assert_eq!(old.rows_projected() + new.rows_projected(), 0);
        loads
    };
    let small = measure(128);
    let large = measure(1_280);
    assert!(
        small > 0 && large <= 3 * small,
        "page loads: {small} vs {large}"
    );
}
