//! The actor can edit an order without access to any of its outputs.

use super::*;
use crate::suite::fixture::lifecycle;
use worth_authz::{Grant, GrantTarget, Rights};
use worth_id::{BranchId, EntityId};
use worth_relational::{DurabilityPolicy, ForkNote, MergeOptions, ReplayAs};

const SERIAL: SchemaAspectId = SchemaAspectId::new(4);

fn orders() -> (Home, EntityId, EntityId) {
    let derived = DerivedDecl::tracked(OUTPUT, |reads, order| {
        let amount = reads
            .get(order, SECOND)?
            .map_or_else(Vec::new, |v| v.to_vec());
        if !amount.is_empty() {
            reads.emit(LINE, InlineBytes::default(), vec![(FIELD, amount)])?;
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(1)]))
    })
    .emits(LINE);
    let home = open(
        &RamDisk::new(),
        builder()
            .aspect(AspectDecl::field(SERIAL, ORDER, FieldPolicy::Open))
            .relation(RelationDecl::new(1, ORDER, LINE))
            .derived(derived)
            .build()
            .unwrap(),
        &clock(),
    );
    let actor = principal(1);
    let order = home
        .act(MAIN, |tx| {
            let order = tx.create(ORDER, 4, SCOPE)?;
            tx.set_principal(actor, true)?;
            lifecycle(tx, actor, MAIN)?;
            tx.grant(&Grant::allow(
                EntityId::new(TableId::new(92), 1, 0),
                actor,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Entity(order),
            ))?;
            Ok(order)
        })
        .unwrap()
        .0;
    (home, order, actor)
}

fn fork(home: &Home, actor: EntityId) -> BranchId {
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| {
        lifecycle(tx, actor, source)?;
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(92), 2, 0),
            actor,
            Rights::of(&[Ability::Merge]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    source
}

#[test]
fn subject_grants_admit_an_edit_and_deletion_without_child_grants() {
    let (home, order, actor) = orders();
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    tx.put(order, SECOND, vec![Value::UInt(4)]).unwrap();
    home.commit(tx).into_result().unwrap();
    let reader = principal(2);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    assert_eq!(
        home.view(MAIN, reader, None)
            .unwrap()
            .entities(LINE, None)
            .unwrap()
            .len(),
        1
    );
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    tx.delete(order).unwrap();
    home.commit(tx).into_result().unwrap();
    assert!(home
        .view(MAIN, reader, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()
        .is_empty());
}

#[test]
fn undo_and_redo_judge_the_written_parent() {
    let (home, order, actor) = orders();
    home.act(MAIN, |tx| tx.put(order, SECOND, vec![Value::UInt(5)]))
        .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    home.undo(MAIN, Some(actor)).unwrap();
    assert_ne!(home.branch(MAIN).unwrap().head(), head);
    home.redo(MAIN, Some(actor)).unwrap();
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn a_merge_can_carry_the_parent_without_a_grant_to_read_its_outputs() {
    let (home, order, actor) = orders();
    let source = fork(&home, actor);
    home.act(source, |tx| tx.put(order, SECOND, vec![Value::UInt(5)]))
        .unwrap();
    home.act(MAIN, |tx| tx.put(order, SERIAL, vec![Value::UInt(7)]))
        .unwrap();
    home.merge_branch(
        MAIN,
        source,
        &MergeOptions {
            actor: Some(actor),
            ..MergeOptions::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(order, SECOND).unwrap(),
        Some(vec![Value::UInt(5)])
    );
}

#[test]
fn a_pick_can_recompute_unreadable_children_from_a_readable_parent() {
    let (home, order, actor) = orders();
    let source = fork(&home, actor);
    let edit = home
        .act(source, |tx| tx.put(order, SECOND, vec![Value::UInt(5)]))
        .unwrap()
        .1
        .commit()
        .unwrap();
    home.cherry_pick(MAIN, edit, Some(ReplayAs { actor, source }), None)
        .unwrap();
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(order, SECOND).unwrap(),
        Some(vec![Value::UInt(5)])
    );
}

#[test]
fn settlement_never_hides_an_unauthorized_attempt_on_an_authored_subject() {
    let (home, _, actor) = orders();
    let other = home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap().0;
    let head = home.branch(MAIN).unwrap().head();
    for value in [1, 2] {
        let mut tx = home.begin(MAIN, Some(actor)).unwrap();
        tx.put(other, OUTPUT, vec![Value::UInt(value)]).unwrap();
        assert!(matches!(
            home.commit(tx).into_result(),
            Err(Error::Authz(_))
        ));
        assert_eq!(home.branch(MAIN).unwrap().head(), head);
    }
}

#[test]
fn an_authored_edge_to_an_emitted_entity_still_needs_both_endpoints() {
    let (home, order, actor) = orders();
    home.act(MAIN, |tx| tx.put(order, SECOND, vec![Value::UInt(5)]))
        .unwrap();
    let reader = principal(2);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let line = home
        .view(MAIN, reader, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()[0];
    let head = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    tx.relate(1, order, line).unwrap();
    assert!(matches!(
        home.commit(tx).into_result(),
        Err(Error::Authz(_))
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}
