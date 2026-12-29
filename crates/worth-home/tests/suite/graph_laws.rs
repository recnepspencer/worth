//! Graph laws and row rules are enforced at each stage of a transaction,
//! and a refused stage leaves nothing behind.

use worth_relational::{Error, RelationDecl, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;
use worth_value::{GraphBreach, GraphLaw};

use super::fixture::unbounded_work;
use super::fixture::{
    clock, home, label, labelled, open, text, GUARDS, LABEL, LINK, NODE, OTHER, OWNS, ROUND, SCOPE,
    SQUARE,
};

fn law(error: Error) -> GraphBreach {
    match error {
        Error::Law { law, .. } => law,
        Error::Stage { cause, .. } => law(*cause),
        other => panic!("expected a law refusal, got {other:?}"),
    }
}

#[test]
fn rows_written_in_one_action_are_read_back_by_the_next() {
    let home = home();
    let node = labelled(&home, "alpha", 3);
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(
        tx.get(node, LABEL).unwrap(),
        Some(vec![text("alpha"), Value::Int(3)])
    );
    assert!(tx.exists(node).unwrap());
}

#[test]
fn a_cycle_through_an_acyclic_relation_is_refused() {
    let home = home();
    let mut tx = home.begin(MAIN, None).unwrap();
    let (a, b, c) = (
        label(&mut tx, "a", 1),
        label(&mut tx, "b", 1),
        label(&mut tx, "c", 1),
    );
    tx.stage(&unbounded_work(), |tx| tx.relate(OWNS, a, b))
        .unwrap();
    tx.stage(&unbounded_work(), |tx| tx.relate(OWNS, b, c))
        .unwrap();
    assert_eq!(
        law(tx
            .stage(&unbounded_work(), |tx| tx.relate(OWNS, c, a))
            .unwrap_err()),
        GraphBreach::Acyclicity
    );
}

#[test]
fn a_self_edge_is_a_cycle_an_acyclic_relation_refuses_though_it_admits_self_edges() {
    const PRECEDES: u32 = 9;
    let schema = Schema::builder()
        .table(NODE)
        .relation(RelationDecl::new(PRECEDES, NODE, NODE).laws(&[GraphLaw::Acyclic]))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let mut tx = home.begin(MAIN, None).unwrap();
    let a = tx.create(NODE, 0, SCOPE).unwrap();
    assert_eq!(
        law(tx
            .stage(&unbounded_work(), |tx| tx.relate(PRECEDES, a, a))
            .unwrap_err()),
        GraphBreach::Acyclicity
    );
}

#[test]
fn a_row_of_a_reachable_from_relation_hangs_from_a_live_root_by_one_edge() {
    const HOLDS: u32 = 9;
    let schema = Schema::builder()
        .table(NODE)
        .table(OTHER)
        .relation(RelationDecl::new(HOLDS, OTHER, NODE).laws(&[GraphLaw::ReachableFrom(OTHER)]))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.stage(&unbounded_work(), |tx| {
        let (root, held) = (tx.create(OTHER, 0, SCOPE)?, tx.create(NODE, 0, SCOPE)?);
        tx.relate(HOLDS, root, held)
    })
    .unwrap();
    let loose = tx.stage(&unbounded_work(), |tx| tx.create(NODE, 0, SCOPE).map(drop));
    assert_eq!(law(loose.unwrap_err()), GraphBreach::MinReachability);
}

#[test]
fn a_second_owner_exceeds_the_incoming_cardinality() {
    let home = home();
    let mut tx = home.begin(MAIN, None).unwrap();
    let (a, b, c) = (
        label(&mut tx, "a", 1),
        label(&mut tx, "b", 1),
        label(&mut tx, "c", 1),
    );
    tx.stage(&unbounded_work(), |tx| tx.relate(OWNS, a, c))
        .unwrap();
    assert_eq!(
        law(tx
            .stage(&unbounded_work(), |tx| tx.relate(OWNS, b, c))
            .unwrap_err()),
        GraphBreach::Cardinality
    );
}

#[test]
fn self_edges_are_refused_unless_declared() {
    let home = home();
    let mut tx = home.begin(MAIN, None).unwrap();
    let a = label(&mut tx, "a", 1);
    assert_eq!(
        law(tx
            .stage(&unbounded_work(), |tx| tx.relate(LINK, a, a))
            .unwrap_err()),
        GraphBreach::SelfEdge
    );
}

#[test]
fn a_symmetric_relation_is_walkable_from_both_ends() {
    let home = home();
    let mut tx = home.begin(MAIN, None).unwrap();
    let (a, b) = (label(&mut tx, "a", 1), label(&mut tx, "b", 1));
    tx.stage(&unbounded_work(), |tx| tx.relate(LINK, a, b))
        .unwrap();
    assert_eq!(tx.targets(LINK, b).unwrap(), vec![a]);
}

#[test]
fn duplicate_unique_values_in_one_scope_are_refused() {
    let home = home();
    labelled(&home, "same", 1);
    let refused = home
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![text("same"), Value::Int(2)])
        })
        .unwrap_err();
    assert!(
        matches!(
            refused,
            Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn exclusive_aspects_cannot_both_be_present() {
    let home = home();
    let node = labelled(&home, "shape", 1);
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.put(node, ROUND, vec![Value::Int(1)]).unwrap();
    tx.put(node, SQUARE, vec![Value::Int(1)]).unwrap();
    assert!(
        matches!(tx.stage(&unbounded_work(), |_| Ok(())).unwrap_err(), Error::Stage { cause, .. } if matches!(*cause, Error::OneOf { .. }))
    );
}

#[test]
fn a_declared_invariant_refuses_a_violating_row() {
    let home = home();
    let refused = home
        .act(MAIN, |tx| Ok(label(tx, "negative", -1)))
        .unwrap_err();
    assert!(
        matches!(
            refused,
            Error::RuleViolated {
                rule: "rank is non-negative",
                ..
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn deleting_an_owner_deletes_what_it_owns() {
    let home = home();
    let (owner, owned) = home
        .act(MAIN, |tx| {
            let (owner, owned) = (label(tx, "owner", 1), label(tx, "owned", 1));
            tx.relate(OWNS, owner, owned)?;
            Ok((owner, owned))
        })
        .unwrap()
        .0;
    let deleted = home.act(MAIN, |tx| tx.delete(owner)).unwrap().0;
    assert_eq!(deleted, vec![owner, owned]);
    assert!(!home.begin(MAIN, None).unwrap().exists(owned).unwrap());
}

#[test]
fn a_blocking_edge_refuses_deleting_its_target() {
    let home = home();
    let target = home
        .act(MAIN, |tx| {
            let (guard, target) = (label(tx, "guard", 1), tx.create(OTHER, 0, SCOPE)?);
            tx.relate(GUARDS, guard, target)?;
            Ok(target)
        })
        .unwrap()
        .0;
    let refused = home.act(MAIN, |tx| tx.delete(target)).unwrap_err();
    assert!(
        matches!(
            refused,
            Error::Law {
                law: GraphBreach::BlockedDelete,
                ..
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn a_refused_stage_names_its_index_and_commits_nothing() {
    let home = home();
    let before = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.stage(&unbounded_work(), |tx| {
        label(tx, "first", 1);
        Ok(())
    })
    .unwrap();
    let refused = tx
        .stage(&unbounded_work(), |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![text("x"), Value::Int(-5)])
        })
        .unwrap_err();
    assert!(
        matches!(refused, Error::Stage { stage: 1, .. }),
        "{refused:?}"
    );
    drop(tx);
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn rows_in_reserved_clusters_cannot_be_created() {
    let home = home();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(matches!(
        tx.create(NODE, u64::MAX, SCOPE),
        Err(Error::ReservedCluster(_))
    ));
}

#[test]
fn a_row_of_the_wrong_width_is_refused() {
    let home = home();
    let node = labelled(&home, "w", 1);
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(matches!(
        tx.put(node, LABEL, vec![text("w")]),
        Err(Error::Shape { .. })
    ));
}
