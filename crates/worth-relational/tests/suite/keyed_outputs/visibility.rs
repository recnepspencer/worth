//! A receipt is emitted by a new line whose order may be hidden on one head.

use super::*;
use crate::suite::fixture::lifecycle;
use worth_authz::{Grant, GrantTarget, Rights};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    DurabilityPolicy, ForkNote, MergeLanding, MergeReadiness, Resolutions, UniqueDecl, Unproduced,
};

const PRICE: SchemaAspectId = SchemaAspectId::new(4);
const BILL: SchemaAspectId = SchemaAspectId::new(5);
const TOTAL: SchemaAspectId = SchemaAspectId::new(6);
const TAX: SchemaAspectId = SchemaAspectId::new(7);

fn billing() -> Home {
    let lines = DerivedDecl::tracked(OUTPUT, |r, order| {
        if r.get(order, SECOND)?.is_some() {
            let amount = r
                .get(order, PRICE)?
                .map_or_else(|| vec![Value::UInt(2)], |v| v.to_vec());
            r.emit(LINE, InlineBytes::default(), vec![(FIELD, amount)])?;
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
            return Err(Unproduced::refused("zero charge"));
        }
        Ok(DerivedOutput::Absent)
    });
    let schema = builder()
        .aspect(AspectDecl::field(PRICE, ORDER, FieldPolicy::Open))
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
    deny: fn(BranchId, EntityId) -> GrantTarget,
) -> (MergeLanding, MergeReadiness) {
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
    home.act(source, |tx| tx.put(order, SECOND, vec![Value::UInt(1)]))
        .unwrap();
    home.act(MAIN, |tx| {
        // Only the claimant is new to the candidate. The existing
        // holder stands on the visible target alone.
        let existing = tx.create(ORDER, 4, SCOPE)?;
        tx.put(existing, SECOND, vec![Value::UInt(1)])?;
        tx.put(existing, PRICE, vec![Value::UInt(1)])?;
        tx.put(order, PRICE, vec![Value::UInt(price)])
    })
    .unwrap();
    let choices = Resolutions::new();
    let trusted = home.preview_merge(MAIN, source, &choices);
    match price {
        0 => assert!(matches!(trusted, Err(Error::Producer(_)))),
        1 => assert_eq!(trusted.unwrap().conflicts.len(), 1),
        _ => assert!(trusted.unwrap().conflicts.is_empty()),
    }
    home.review_merge((MAIN, source), &choices, (reader.into(), reader))
        .unwrap()
}

fn same_preview(price: u64, deny: fn(BranchId, EntityId) -> GrantTarget) {
    let (good, ready) = review(3, deny);
    let (hidden, verdict) = review(price, deny);
    assert!(good.preview.conflicts.is_empty() && good.landed.is_some());
    assert_eq!(hidden.preview.conflicts, good.preview.conflicts);
    assert_eq!(hidden.landed, good.landed);
    assert_eq!(hidden.preview.fast_forward, good.preview.fast_forward);
    assert_eq!(verdict, ready);
}

#[test]
fn a_source_deny_hides_a_new_receipts_unique_collision() {
    same_preview(1, |source, _| GrantTarget::Branch(source));
}

#[test]
fn a_source_deny_hides_a_new_receipts_refusal() {
    same_preview(0, |source, _| GrantTarget::Branch(source));
}

#[test]
fn an_order_deny_hides_a_new_receipts_unique_collision() {
    same_preview(1, |_, order| GrantTarget::Entity(order));
}

#[test]
fn an_order_deny_hides_a_new_receipts_refusal() {
    same_preview(0, |_, order| GrantTarget::Entity(order));
}
