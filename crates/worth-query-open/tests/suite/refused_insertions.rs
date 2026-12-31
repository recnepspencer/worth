//! Catching a missing home reference must not leave a branch row behind.

use worth_query_decl::lowering::Writes;
use worth_query_decl::{
    lowering::Reads, worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
    WorthEntity,
};
use worth_query_host::{Acted, Error, Home, Run, Session, SnapshotRead};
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

#[derive(WorthAction)]
#[worth(name = "orders.edit", writes(Order, Buyer, Delivery, Supplier))]
struct Edit {}

#[derive(WorthAction)]
#[worth(name = "orders.redirect", writes(Order::SUPPLIER))]
struct Redirect {}

// Exercise runtime confinement even with a handwritten permission.
impl Reads<Order> for Redirect {}
impl Writes<Order> for Redirect {}

worth_program! {
    struct Orders;
    name: "orders",



    declare: [Supplier, Order, Buyer, Edit, Redirect, Delivery],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn orders() -> (Home<Orders>, Session<Orders>, [EntityRef<Supplier>; 3]) {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([3; 32]));
    let home = worth_query_open::HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap()
        .0;
    let actor = principal(&home, "buyer", EDITOR);
    let editor = home.session(actor).unwrap();
    let (mut suppliers, _) = editor
        .act(Run::fresh(actor, Edit {}), |d, _| {
            Ok([
                d.insert(Supplier { name: text("one") })?,
                d.insert(Supplier { name: text("two") })?,
                d.insert(Supplier {
                    name: text("three"),
                })?,
            ])
        })
        .and_then(Acted::executed)
        .unwrap();
    suppliers.sort();
    editor
        .act(Run::fresh(actor, Edit {}), |d, _| d.delete(suppliers[2]))
        .and_then(Acted::executed)
        .unwrap();
    (home, editor, suppliers)
}

#[test]
fn a_caught_insert_cannot_publish_a_whole_row_under_a_field_declaration() {
    let (_, editor, [old, new, gone]) = orders();
    let actor = editor.principal();
    let (order, _) = editor
        .act(Run::fresh(actor, Edit {}), |d, _| {
            d.insert(Order { supplier: old })
        })
        .and_then(Acted::executed)
        .unwrap();
    let head = editor.pin().unwrap().commit();
    editor
        .act(Run::fresh(actor, Redirect {}), |d, _| {
            let refused = d.insert(Order { supplier: gone });
            assert!(matches!(refused, Err(ref __e) if __e.not_found() == Some(gone.id())));
            d.edit_ordered(
                &[new],
                |_, &value| Ok::<_, Error>(value),
                |s, value| s.set(order, Order::SUPPLIER, value),
            )
        })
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
    let landed = editor.act(Run::fresh(actor, Redirect {}), |d, _| {
        d.insert(Order { supplier: old })
    });
    assert!(matches!(
        landed,
        Err(ref __e) if __e.code() == "HOST_UNDECLARED_WRITE"));
    assert_eq!(editor.pin().unwrap().commit(), pin.commit());
}

#[test]
fn an_ordinary_refused_insertion_makes_no_commit() {
    let (_, editor, [_, _, gone]) = orders();
    let head = editor.pin().unwrap().commit();
    let (_, receipt) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
            let refused = d.insert(Order { supplier: gone });
            assert!(matches!(refused, Err(ref __e) if __e.not_found() == Some(gone.id())));
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.commit(), None);
    assert_eq!(editor.pin().unwrap().commit(), head);
}

#[test]
fn a_refused_principal_is_absent_and_can_be_placed_again_in_the_same_attempt() {
    let (_, editor, [good, _, gone]) = orders();
    let actor = editor.principal();
    let buyer = EntityRef::<Buyer>::new(actor).unwrap();
    editor
        .act(Run::fresh(actor, Edit {}), |d, _| {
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
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(editor.pin().unwrap().row(buyer).unwrap().supplier, good);
}

#[test]
fn a_refused_payload_keeps_deciding_reads_but_no_edge_or_reference() {
    let (home, editor, [first, other, gone]) = orders();
    let actor = editor.principal();
    let concurrent = home.session(actor).unwrap();
    let ((buyer, order), _) = editor
        .act(Run::fresh(actor, Edit {}), |d, _| {
            Ok((
                d.place_principal(actor, Buyer { supplier: other })?,
                d.insert(Order { supplier: other })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let head = editor.pin().unwrap().commit();
    let mut attempts = 0;
    let (_, receipt) = editor
        .act(Run::fresh(actor, Edit {}), |d, _| {
            attempts += 1;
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
            if attempts == 1 {
                concurrent
                    .act(Run::fresh(actor, Edit {}), |d, _| {
                        d.put(
                            first,
                            Supplier {
                                name: text("changed"),
                            },
                        )
                    })?
                    .executed()?;
            }
            d.insert(Order { supplier: other })
        })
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
        .act(Run::fresh(actor, Edit {}), |d, _| d.delete(first))
        .and_then(Acted::executed)
        .unwrap();
}
