//! The actor can edit an order without access to any of its outputs.

use super::*;
use crate::suite::fixture::lifecycle;
use crate::suite::governed::{distinct, govern_merges, POLICY, REVIEW};
use worth_authz::{Grant, GrantTarget, Rights};
use worth_home::{ForkNote, MergeOptions, ReplayActor, ReplayAs};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, DurabilityPolicy, NameSpec, NamingBatch,
    OfRelation, RelationEdge,
};

const RESERVE: SchemaAspectId = SchemaAspectId::new(5);
const SERIAL: SchemaAspectId = SchemaAspectId::new(4);

fn orders() -> (Home, EntityId, EntityId) {
    let derived = DerivedDecl::tracked(OUTPUT, |reads, order| {
        let amount = reads
            .get(order, SECOND)?
            .or(reads.get(order, RESERVE)?)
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
            .aspect(AspectDecl::field(RESERVE, ORDER, FieldPolicy::Open))
            .relation(RelationDecl::new(1, ORDER, LINE))
            .relation(RelationDecl::new(2, LINE, RECEIPT))
            .relation(RelationDecl::new(4, ORDER, RECEIPT).law(GraphLaw::CrossContext))
            .relation(
                RelationDecl::new(3, RECEIPT, LINE)
                    .law(GraphLaw::OnDelete(worth_value::DeleteRule::Detach)),
            )
            .naming(worth_relational::NamingScheme::new(1))
            .branch_policy(BranchPolicyDecl::new(POLICY).approval(ApprovalDecl::new(
                REVIEW,
                ApprovalTouch::Table(RECEIPT),
                distinct(1),
            )))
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
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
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
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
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
    home.undo(&home.expected_head(MAIN).unwrap(), Some(actor))
        .unwrap();
    assert_ne!(home.branch(MAIN).unwrap().head(), head);
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, Some(actor.into())))
        .unwrap();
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
fn merging_an_order_move_can_refresh_a_named_edge_to_an_unreadable_receipt() {
    let (home, order, actor) = orders();
    let destination = ScopeKey::__from_raw_storage(3);
    for scope in [SCOPE, destination] {
        admit(&home, actor, scope, &[Ability::Read, Ability::Write]);
    }
    let receipt = home
        .act(MAIN, |tx| {
            tx.create(RECEIPT, 4, ScopeKey::__from_raw_storage(2))
        })
        .unwrap()
        .0;
    let source = fork(&home, actor);
    let (names, _) = home
        .act(MAIN, |tx| {
            tx.relate(4, order, receipt)?;
            let mut batch = NamingBatch::<OfRelation>::new();
            batch.birth(
                RelationEdge::new(4, order, receipt),
                NameSpec::new(1, b"receipt"),
            );
            tx.name(&batch)
        })
        .unwrap();
    home.act(source, |tx| tx.move_scope(order, destination))
        .unwrap();
    let options = MergeOptions {
        actor: Some(actor),
        ..MergeOptions::default()
    };
    // Explicitly rewriting the same edge is still an attempted edit.
    let head = home.branch(MAIN).unwrap().head();
    let mut rewrite = |tx: &mut worth_relational::Tx| tx.relate(4, order, receipt);
    let result = home.merge_branch(MAIN, source, &options, Some(&mut rewrite));
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    home.merge_branch(MAIN, source, &options, None).unwrap();
    let mut landed = home.begin(MAIN, None).unwrap();
    assert_eq!(landed.scope_of(order).unwrap(), Some(destination));
    assert_eq!(landed.targets(4, order).unwrap(), [receipt]);
    assert!(landed.lineage(names[0][0]).unwrap().is_live());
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
    let actor = actor.into();
    let by = ReplayActor::Principal(ReplayAs { actor, source });
    home.cherry_pick(MAIN, edit, by, None).unwrap();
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
        let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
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
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    tx.relate(1, order, line).unwrap();
    assert!(matches!(
        home.commit(tx).into_result(),
        Err(Error::Authz(_))
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

fn linked_order(kind: u32) -> (Home, EntityId, EntityId) {
    let (home, order, actor) = orders();
    let reader = principal(2);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    home.act(MAIN, |tx| tx.put(order, SECOND, vec![Value::UInt(5)]))
        .unwrap();
    let line = home
        .view(MAIN, reader, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()[0];
    home.act(MAIN, |tx| {
        if kind == 0 {
            tx.name_entity(line, &worth_relational::NameSpec::new(1, b"line"))?;
            return Ok(());
        }
        let other = tx.create(RECEIPT, 4, SCOPE)?;
        match kind {
            2 => tx.relate(kind, line, other),
            _ => tx.relate(kind, other, line),
        }
    })
    .unwrap();
    (home, order, actor)
}

fn denied_retraction(kind: u32) {
    let (home, order, actor) = linked_order(kind);
    let head = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    tx.remove(order, SECOND).unwrap();
    assert!(matches!(
        home.commit(tx).into_result(),
        Err(Error::Authz(_))
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn retracting_a_line_cannot_retire_its_name_without_holder_rights() {
    denied_retraction(0);
}

#[test]
fn retracting_a_line_cannot_detach_an_edge_in_either_direction_without_rights() {
    for kind in [2, 3] {
        denied_retraction(kind);
    }
}

#[test]
fn restoring_a_retracted_line_requires_rights_to_reattach_its_edge() {
    let (home, order, actor) = linked_order(2);
    home.act(MAIN, |tx| tx.remove(order, SECOND)).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    assert!(matches!(
        home.undo(&home.expected_head(MAIN).unwrap(), Some(actor)),
        Err(Error::Authz(_))
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn replaying_a_retraction_checks_source_access_to_the_detached_edge() {
    let (home, order, actor) = linked_order(3);
    let source = fork(&home, actor);
    let edit = home
        .act(source, |tx| tx.remove(order, SECOND))
        .unwrap()
        .1
        .commit()
        .unwrap();
    let head = home.branch(MAIN).unwrap().head();
    let actor = actor.into();
    let by = ReplayActor::Principal(ReplayAs { actor, source });
    let result = home.cherry_pick(MAIN, edit, by, None);
    assert!(
        matches!(result, Err(Error::Authz(worth_authz::Error::RowsOutOfReach {
        ability: Ability::Read, branch, ..
    })) if branch == source),
        "{result:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

fn joint_retraction(kind: u32) -> (Home, BranchId, EntityId) {
    let (home, order, actor) = linked_order(kind);
    // Both heads retain the line and its original links. Only the merge
    // removes both amounts, so neither side's diff contains the cleanup.
    home.act(MAIN, |tx| tx.put(order, RESERVE, vec![Value::UInt(5)]))
        .unwrap();
    let source = fork(&home, actor);
    home.act(source, |tx| tx.remove(order, SECOND)).unwrap();
    home.act(MAIN, |tx| tx.remove(order, RESERVE)).unwrap();
    (home, source, actor)
}

fn merge_retraction(kind: u32) {
    let (home, source, actor) = joint_retraction(kind);
    let options = MergeOptions {
        actor: Some(actor),
        ..MergeOptions::default()
    };
    let head = home.branch(MAIN).unwrap().head();
    let result = home.merge_branch(MAIN, source, &options, None);
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.merge_branch(MAIN, source, &options, None).unwrap();
    assert!(home
        .view(MAIN, actor, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()
        .is_empty());
}

#[test]
fn merging_a_retraction_requires_rights_to_retire_a_target_name() {
    merge_retraction(0);
}

#[test]
fn merging_a_retraction_requires_rights_to_detach_a_target_edge() {
    for kind in [2, 3] {
        merge_retraction(kind);
    }
}

#[test]
fn detaching_a_target_edge_during_settlement_needs_the_endpoint_tables_approval() {
    let (home, source, actor) = joint_retraction(2);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    govern_merges(&home, MAIN);
    let head = home.branch(MAIN).unwrap().head();
    let options = MergeOptions {
        actor: Some(actor),
        ..MergeOptions::default()
    };
    let result = home.merge_branch(MAIN, source, &options, None);
    assert!(
        matches!(
            result,
            Err(Error::Authz(worth_authz::Error::QuorumUnmet {
                rule: REVIEW,
                ..
            }))
        ),
        "{result:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}
