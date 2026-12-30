//! A receipt is emitted by a line whose order may be hidden on one head.

use super::super::fixture::unbounded_work;
use super::*;
use crate::suite::fixture::lifecycle;
use worth_authz::{Grant, GrantTarget, Rights};
use worth_home::{ApprovalReadiness, ForkNote, MergeLanding};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ConflictKind, DurabilityPolicy, NameSpec, NamingScheme, Resolutions, UniqueDecl,
};

const PRICE: SchemaAspectId = SchemaAspectId::new(4);
const BILL: SchemaAspectId = SchemaAspectId::new(5);
const TOTAL: SchemaAspectId = SchemaAspectId::new(6);
const TAX: SchemaAspectId = SchemaAspectId::new(7);
const ESTIMATE: SchemaAspectId = SchemaAspectId::new(8);

fn billing() -> Home {
    let lines = DerivedDecl::tracked(OUTPUT, |r, order| {
        if r.get(order, SECOND)?.is_some() {
            let amount = r
                .get(order, PRICE)?
                .map_or_else(|| vec![Value::UInt(2)], |v| v.to_vec());
            r.emit(LINE, InlineBytes::default(), vec![(FIELD, amount)])?;
        } else if let Some(estimate) = r.get(order, ESTIMATE)? {
            r.emit(
                LINE,
                InlineBytes::default(),
                vec![(FIELD, estimate.to_vec())],
            )?;
        }
        Ok(DerivedOutput::Absent)
    })
    .emits(LINE);
    let charges = DerivedDecl::tracked(BILL, |r, line| {
        let amount = r.get(line, FIELD)?.unwrap().to_vec();
        r.emit(RECEIPT, InlineBytes::default(), vec![(TOTAL, amount)])?;
        Ok(DerivedOutput::Absent)
    })
    .emits(RECEIPT);
    let tax = DerivedDecl::tracked(TAX, |r, receipt| {
        if r.get(receipt, TOTAL)?.as_deref() == Some(&[Value::UInt(0)]) {
            return Err(crate::suite::fixture::refused("zero charge"));
        }
        Ok(DerivedOutput::Absent)
    });
    let schema = builder()
        .aspect(AspectDecl::field(PRICE, ORDER, FieldPolicy::Open))
        .aspect(AspectDecl::field(ESTIMATE, ORDER, FieldPolicy::Open))
        .aspect(AspectDecl::field(BILL, LINE, FieldPolicy::Open))
        .aspect(AspectDecl::field(TOTAL, RECEIPT, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAX, RECEIPT, FieldPolicy::Open))
        .unique(UniqueDecl::new(TOTAL, 0))
        .derived(lines)
        .derived(charges)
        .derived(tax)
        .build()
        .unwrap();
    open(&RamDisk::new(), schema, &clock())
}

fn review(
    price: u64,
    standing: bool,
    deny: fn(BranchId, EntityId) -> GrantTarget,
) -> (MergeLanding, ApprovalReadiness) {
    let home = billing();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let order = home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap().0;
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| {
        lifecycle(tx, reader, source)?;
        tx.grant(&Grant::deny(
            EntityId::new(TableId::new(97), 1, 0),
            reader,
            Rights::of(&[Ability::Read]),
            deny(source, order),
        ))
    })
    .unwrap();
    // Only the source activates the final price. An estimate on MAIN
    // gives the candidate an existing line and receipt to update in place.
    home.act(source, |tx| tx.put(order, SECOND, vec![Value::UInt(1)]))
        .unwrap();
    home.act(MAIN, |tx| {
        if standing {
            tx.put(order, ESTIMATE, vec![Value::UInt(2)])?;
        }
        tx.put(order, PRICE, vec![Value::UInt(price)])?;
        // The existing holder stands on the visible target alone.
        let existing = tx.create(ORDER, 4, SCOPE)?;
        tx.put(existing, SECOND, vec![Value::UInt(1)])?;
        tx.put(existing, PRICE, vec![Value::UInt(1)])
    })
    .unwrap();
    let receipts = home
        .view(MAIN, reader, None)
        .unwrap()
        .entities(RECEIPT, None)
        .unwrap();
    assert_eq!(receipts.len(), if standing { 2 } else { 1 });
    let choices = Resolutions::new();
    let trusted = home.preview_merge(MAIN, source, &choices, &unbounded_work());
    match price {
        0 => assert!(crate::suite::fixture::refused_for(
            &trusted.err().unwrap(),
            "zero charge"
        )),
        1 => assert_eq!(trusted.unwrap().conflicts.len(), 1),
        _ => assert!(trusted.unwrap().conflicts.is_empty()),
    }
    home.ref_transaction(MAIN, reader.into())
        .review_merge(
            source,
            &choices,
            reader,
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap()
}

fn same_preview(price: u64, standing: bool, deny: fn(BranchId, EntityId) -> GrantTarget) {
    let (good, ready) = review(3, standing, deny);
    let (hidden, verdict) = review(price, standing, deny);
    assert!(good.preview.conflicts.is_empty() && good.landed.is_some());
    assert_eq!(hidden.preview.conflicts, good.preview.conflicts);
    assert_eq!(hidden.landed, good.landed);
    assert_eq!(hidden.preview.fast_forward, good.preview.fast_forward);
    assert_eq!(verdict, ready);
}

#[test]
fn a_source_deny_hides_a_new_receipts_unique_collision() {
    same_preview(1, false, |source, _| GrantTarget::Branch(source));
}

#[test]
fn a_source_deny_hides_a_new_receipts_refusal() {
    same_preview(0, false, |source, _| GrantTarget::Branch(source));
}

#[test]
fn an_order_deny_hides_a_new_receipts_unique_collision() {
    same_preview(1, false, |_, order| GrantTarget::Entity(order));
}

#[test]
fn an_order_deny_hides_a_new_receipts_refusal() {
    same_preview(0, false, |_, order| GrantTarget::Entity(order));
}

#[test]
fn a_source_deny_hides_collisions_on_a_standing_receipt() {
    same_preview(1, true, |source, _| GrantTarget::Branch(source));
}

#[test]
fn a_source_deny_hides_refusals_on_a_standing_receipt() {
    same_preview(0, true, |source, _| GrantTarget::Branch(source));
}

#[test]
fn an_order_deny_hides_collisions_on_a_standing_receipt() {
    same_preview(1, true, |_, order| GrantTarget::Entity(order));
}

#[test]
fn an_order_deny_hides_refusals_on_a_standing_receipt() {
    same_preview(0, true, |_, order| GrantTarget::Entity(order));
}

#[test]
fn a_hidden_identified_row_cannot_block_a_visible_line_retraction_in_review() {
    let endpoints = SchemaAspectId::new(9);
    let producer = DerivedDecl::tracked(OUTPUT, |r, order| {
        if let Some(amount) = r.get(order, SECOND)? {
            r.emit(LINE, InlineBytes::default(), vec![(FIELD, amount.to_vec())])?;
        }
        Ok(DerivedOutput::Absent)
    })
    .emits(LINE);
    let schema = builder()
        .aspect(AspectDecl::fields(
            endpoints,
            RECEIPT,
            &[FieldPolicy::Open; 2],
        ))
        .relation(RelationDecl::new(1, LINE, ORDER).identified_by(endpoints))
        .derived(producer)
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let order = home
        .act(MAIN, |tx| {
            let order = tx.create(ORDER, 4, SCOPE)?;
            tx.put(order, SECOND, vec![Value::UInt(1)])?;
            Ok(order)
        })
        .unwrap()
        .0;
    let line = home
        .view(MAIN, reader, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()[0];
    let b = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(b, |tx| tx.remove(order, SECOND)).unwrap();
    home.act(MAIN, |tx| {
        lifecycle(tx, reader, b)?;
        let row = tx.create(RECEIPT, 4, SCOPE)?;
        tx.put(
            row,
            endpoints,
            vec![Value::Entity(line), Value::Entity(order)],
        )?;
        tx.grant(&Grant::deny(
            EntityId::new(TableId::new(97), 1, 0),
            reader,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(row),
        ))
    })
    .unwrap();
    let choices = Resolutions::new();
    assert!(matches!(
        home.preview_merge(MAIN, b, &choices, &unbounded_work()),
        Err(Error::Schema(
            "retraction would erase an identified relation"
        ))
    ));
    let (review, _) = home
        .ref_transaction(MAIN, reader.into())
        .review_merge(b, &choices, reader, &Default::default(), &unbounded_work())
        .unwrap();
    assert!(review.preview.conflicts.is_empty());
    assert!(review.landed.is_some());
}

#[test]
fn a_reader_sees_competing_names_for_a_standing_line() {
    let schema = builder()
        .derived(writer(OUTPUT, LINE))
        .naming(NamingScheme::new(1))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap();
    let line = home
        .view(MAIN, reader, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()[0];
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| {
        lifecycle(tx, reader, source)?;
        tx.name_entity(line, &NameSpec::new(1, b"target"))
    })
    .unwrap();
    home.act(source, |tx| {
        tx.name_entity(line, &NameSpec::new(1, b"source"))
    })
    .unwrap();
    let (review, _) = home
        .ref_transaction(MAIN, reader.into())
        .review_merge(
            source,
            &Resolutions::new(),
            reader,
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap();
    assert_eq!(review.preview.conflicts.len(), 1);
    let conflict = review.preview.conflicts[0];
    assert_eq!(conflict.kind(), ConflictKind::HolderCollision);
    assert_eq!(conflict.entity(), line);
    assert!(review.landed.is_none());
}
