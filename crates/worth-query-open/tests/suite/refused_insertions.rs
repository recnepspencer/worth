//! Catching a missing home reference must not leave a branch row behind.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use worth_query_decl::lowering::Writes;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthAction, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, Home, InstalledAction, Run, Session, SnapshotRead};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{OpsCommittedExt, OpsDraftAdvancedExt, OpsReadExt};

use super::fixture::{clock, principal, text, Order, Supplier, EDITOR, HOME};

#[derive(WorthEntity)]
#[worth(name = "orders.buyer", principal)]
struct Buyer {
    #[worth(weak_ref = "issuing supplier")]
    supplier: EntityRef<Supplier>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "orders.delivery", from = Buyer, to = Order, identifiable)]
struct Delivery {
    #[worth(weak_ref = "original dispatch supplier")]
    source: EntityRef<Supplier>,
    #[worth(weak_ref = "fallback supplier at dispatch")]
    backup: EntityRef<Supplier>,
}

#[derive(Clone, Default)]
struct OrdersRace {
    attempts: Arc<AtomicUsize>,
    on_first: Arc<Mutex<Option<(Home<Orders>, EntityId, EntityRef<Supplier>)>>>,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "orders.redirect_op")]
#[repr(u8)]
enum RedirectOp {
    CaughtInsertThenEditOrdered {
        gone: EntityRef<Supplier>,
        order: EntityRef<Order>,
        new: EntityRef<Supplier>,
    } = 1,
    DirectInsert {
        supplier: EntityRef<Supplier>,
    } = 2,
}

#[derive(WorthAction)]
#[worth(name = "orders.redirect", writes(Order::SUPPLIER))]
struct Redirect {
    op: RedirectOp,
}

// Exercise runtime confinement even with a handwritten permission.
impl Writes<Order> for Redirect {}

impl InstalledAction<Orders> for Redirect {
    type Output = ();
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, Orders, Self>,
        input: Self,
        _resources: &<Orders as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<(), Error> {
        match input.op {
            RedirectOp::CaughtInsertThenEditOrdered { gone, order, new } => {
                let refused = d.insert(Order { supplier: gone });
                assert!(matches!(refused, Err(ref __e) if __e.not_found() == Some(gone.id())));
                d.edit_ordered(
                    &[new],
                    |_, &value| Ok::<_, Error>(value),
                    |s, value| s.set(order, Order::SUPPLIER, value),
                )
            }
            RedirectOp::DirectInsert { supplier } => d.insert(Order { supplier }).map(drop),
        }
    }
}

#[worth_query_host::action(name = "orders.seed_suppliers", writes(Supplier))]
fn seed_suppliers(
    d: &mut Draft<'_, Orders, SeedSuppliers>,
) -> Result<[EntityRef<Supplier>; 3], Error> {
    Ok([
        d.insert(Supplier { name: text("one") })?,
        d.insert(Supplier { name: text("two") })?,
        d.insert(Supplier {
            name: text("three"),
        })?,
    ])
}

#[worth_query_host::action(name = "orders.delete_supplier", writes(Supplier))]
fn delete_supplier(
    d: &mut Draft<'_, Orders, DeleteSupplier>,
    row: EntityRef<Supplier>,
) -> Result<(), Error> {
    d.delete(row)
}

#[worth_query_host::action(name = "orders.set_supplier_name", writes(Supplier))]
fn set_supplier_name(
    d: &mut Draft<'_, Orders, SetSupplierName>,
    row: EntityRef<Supplier>,
    name: BoundedString<32>,
) -> Result<(), Error> {
    d.set(row, Supplier::NAME, name)
}

#[worth_query_host::action(name = "orders.insert_order", writes(Order))]
fn insert_order(
    d: &mut Draft<'_, Orders, InsertOrder>,
    supplier: EntityRef<Supplier>,
) -> Result<EntityRef<Order>, Error> {
    d.insert(Order { supplier })
}

#[worth_query_host::action(name = "orders.catch_refused_insert", writes(Order))]
fn catch_refused_insert(
    d: &mut Draft<'_, Orders, CatchRefusedInsert>,
    gone: EntityRef<Supplier>,
) -> Result<(), Error> {
    let refused = d.insert(Order { supplier: gone });
    assert!(matches!(refused, Err(ref __e) if __e.not_found() == Some(gone.id())));
    Ok(())
}

#[worth_query_host::action(
    name = "orders.retry_principal_placement",
    writes(Order, Buyer, Delivery)
)]
fn retry_principal_placement(
    d: &mut Draft<'_, Orders, RetryPrincipalPlacement>,
    actor: worth_query_decl::Principal,
    good: EntityRef<Supplier>,
    gone: EntityRef<Supplier>,
) -> Result<EntityRef<Buyer>, Error> {
    let actor = actor.id();
    let buyer = EntityRef::<Buyer>::new(actor).unwrap();
    let order = d.insert(Order { supplier: good })?;
    let refused = d.place_principal(actor, Buyer { supplier: gone });
    assert!(matches!(refused, Err(ref __e) if __e.not_found() == Some(gone.id())));
    assert!(d.get_row(buyer)?.is_none());
    // A stale created entry would bypass the visibility check on this endpoint.
    let edge = d.relate_identified(
        buyer,
        order,
        Delivery {
            source: good,
            backup: good,
        },
    );
    assert!(matches!(edge, Err(ref __e) if __e.not_found() == Some(actor)));
    d.place_principal(actor, Buyer { supplier: good })
}

#[worth_query_host::action(name = "orders.seed_buyer_and_order", writes(Buyer, Order))]
fn seed_buyer_and_order(
    d: &mut Draft<'_, Orders, SeedBuyerAndOrder>,
    actor: worth_query_decl::Principal,
    supplier: EntityRef<Supplier>,
) -> Result<(EntityRef<Buyer>, EntityRef<Order>), Error> {
    let actor = actor.id();
    Ok((
        d.place_principal(actor, Buyer { supplier })?,
        d.insert(Order { supplier })?,
    ))
}

#[worth_query_host::action(
    name = "orders.refused_payload_then_insert",
    writes(Delivery, Order),
    with = OrdersRace
)]
fn refused_payload_then_insert(
    d: &mut Draft<'_, Orders, RefusedPayloadThenInsert>,
    race: &OrdersRace,
    buyer: EntityRef<Buyer>,
    order: EntityRef<Order>,
    first: EntityRef<Supplier>,
    other: EntityRef<Supplier>,
    gone: EntityRef<Supplier>,
) -> Result<EntityRef<Order>, Error> {
    let attempt = race.attempts.fetch_add(1, Ordering::SeqCst) + 1;
    // Targets are checked in id order. Only the refused payload reads first.
    let edge = d.relate_identified(
        buyer,
        order,
        Delivery {
            source: first,
            backup: gone,
        },
    );
    assert!(matches!(edge, Err(ref __e) if __e.not_found() == Some(gone.id())));
    if attempt == 1 {
        let trigger = race.on_first.lock().unwrap().clone();
        if let Some((home, actor, target)) = trigger {
            home.session(actor)?
                .act(Run::fresh(SetSupplierName {
                    row: target,
                    name: text("changed"),
                }))?
                .executed()?;
        }
    }
    d.insert(Order { supplier: other })
}

worth_program! {
    struct Orders;
    name: "orders",



    resources: [OrdersRace],
    declare: [
        Supplier, Order, Buyer,
        Redirect, SeedSuppliers, DeleteSupplier, SetSupplierName, InsertOrder,
        CatchRefusedInsert, RetryPrincipalPlacement, SeedBuyerAndOrder, RefusedPayloadThenInsert,
        Delivery
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn orders() -> (
    Home<Orders>,
    Session<Orders>,
    [EntityRef<Supplier>; 3],
    OrdersRace,
) {
    let race = OrdersRace::default();
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([3; 32]));
    let home = worth_query_open::HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config)
        .provide(race.clone())
        .open()
        .unwrap()
        .0;
    let actor = principal(&home, "buyer", EDITOR);
    let editor = home.session(actor).unwrap();
    let (mut suppliers, _) = editor
        .act(Run::fresh(SeedSuppliers {}))
        .and_then(Acted::executed)
        .unwrap();
    suppliers.sort();
    editor
        .act(Run::fresh(DeleteSupplier { row: suppliers[2] }))
        .and_then(Acted::executed)
        .unwrap();
    (home, editor, suppliers, race)
}

#[test]
fn a_caught_insert_cannot_publish_a_whole_row_under_a_field_declaration() {
    let (_, editor, [old, new, gone], _) = orders();
    let (order, _) = editor
        .act(Run::fresh(InsertOrder { supplier: old }))
        .and_then(Acted::executed)
        .unwrap();
    let head = editor.pin().unwrap().commit();
    editor
        .act(Run::fresh(Redirect {
            op: RedirectOp::CaughtInsertThenEditOrdered { gone, order, new },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    assert_eq!(pin.row(order).unwrap().supplier, new);
    let changes = pin
        .diff_from(
            &editor
                .pin_at(worth_query_host::PinTarget::Commit(head))
                .unwrap(),
        )
        .unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].entity, order.id());
    let landed = editor.act(Run::fresh(Redirect {
        op: RedirectOp::DirectInsert { supplier: old },
    }));
    assert!(matches!(
        landed,
        Err(ref __e) if __e.code() == "HOST_UNDECLARED_WRITE"));
    assert_eq!(editor.pin().unwrap().commit(), pin.commit());
}

#[test]
fn an_ordinary_refused_insertion_makes_no_commit() {
    let (_, editor, [_, _, gone], _) = orders();
    let head = editor.pin().unwrap().commit();
    let (_, receipt) = editor
        .act(Run::fresh(CatchRefusedInsert { gone }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.commit(), None);
    assert_eq!(editor.pin().unwrap().commit(), head);
}

#[test]
fn a_refused_principal_is_absent_and_can_be_placed_again_in_the_same_attempt() {
    let (_, editor, [good, _, gone], _) = orders();
    let actor = editor.principal();
    let buyer = EntityRef::<Buyer>::new(actor).unwrap();
    editor
        .act(Run::fresh(RetryPrincipalPlacement {
            actor: worth_query_decl::Principal::of(buyer),
            good,
            gone,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().row(buyer).unwrap().supplier, good);
}

#[test]
fn a_refused_payload_keeps_deciding_reads_but_no_edge_or_reference() {
    let (home, editor, [first, other, gone], race) = orders();
    let actor = editor.principal();
    let buyer_ref = EntityRef::<Buyer>::new(actor).unwrap();
    let ((buyer, order), _) = editor
        .act(Run::fresh(SeedBuyerAndOrder {
            actor: worth_query_decl::Principal::of(buyer_ref),
            supplier: other,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let head = editor.pin().unwrap().commit();
    *race.on_first.lock().unwrap() = Some((home.clone(), actor, first));
    let (_, receipt) = editor
        .act(Run::fresh(RefusedPayloadThenInsert {
            buyer,
            order,
            first,
            other,
            gone,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.attempts(), 2);
    let changes = (editor.pin().unwrap())
        .diff_from(
            &editor
                .pin_at(worth_query_host::PinTarget::Commit(head))
                .unwrap(),
        )
        .unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    editor
        .act(Run::fresh(DeleteSupplier { row: first }))
        .and_then(Acted::executed)
        .unwrap();
}
