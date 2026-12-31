use super::*;
use worth_query_ops::{OpsCommittedExt, OpsConflictReviewExt, OpsDraftAdvancedExt, OpsReadExt};

#[test]
fn foreign_and_absent_roots_refuse_assignment_before_any_callback() {
    let runs = Arc::default();
    let home = open(&RamDisk::new(), &runs);
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let public = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let private = act(&s, |d| d.insert(Warehouse { revision: 1 }));
    let hidden = shelf(&s, private, "");
    let shown = shelf(&s, public, "");
    hide(&home, &reader, private);
    let fork = s.branches().create("hidden").unwrap();
    admit_fork(&home, &reader, fork);
    s.branches().switch(fork).unwrap();
    let name = birth(&s, hidden);
    let target = s.pin().unwrap().named::<ShelfNames>(hidden).unwrap();
    let refuse = |branch| {
        s.branches().switch(branch).unwrap();
        s.act(Run::fresh(s.principal(), Stock {}), |d, _| {
            d.insert(
                NewTicket {
                    warehouse: public,
                    target: None,
                    shelf: Some(target),
                }
                .build()?,
            )
        })
        .and_then(Acted::executed)
        .unwrap_err()
        .to_string()
    };
    assert_eq!(refuse(MAIN), refuse(fork));
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    assert!(reader.pin().unwrap().named::<ShelfNames>(hidden).is_err());
    let _ = (shown, name);
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Entity(private.id()),
            worth_query_host::grant_named(b"private"),
        )
    })
    .unwrap();
    reader.branches().switch(fork).unwrap();
    let private_ticket = watch(&s, private, None, Some(target));
    assert_eq!(
        reader
            .pin()
            .unwrap()
            .output::<Follow>(private_ticket)
            .unwrap(),
        Some(holders(vec![hidden.id()]))
    );
    assert_eq!(runs.load(Ordering::Relaxed), 1);
}

#[test]
fn adding_a_withheld_split_sibling_changes_neither_bytes_nor_callbacks() {
    let runs = Arc::default();
    let home = open(&RamDisk::new(), &runs);
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let public = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let private = act(&s, |d| d.insert(Warehouse { revision: 1 }));
    let hidden = shelf(&s, private, "");
    let [root, a, b] = std::array::from_fn(|_| shelf(&s, public, ""));
    let name = birth(&s, root);
    hide(&home, &reader, private);
    let ticket = watch(
        &s,
        public,
        None,
        Some(s.pin().unwrap().named::<ShelfNames>(root).unwrap()),
    );
    let fork = s.branches().create("third").unwrap();
    admit_fork(&home, &reader, fork);
    let observe = |third| {
        runs.store(0, Ordering::Relaxed);
        let mut parts = vec![(Side { index: 1 }, a), (Side { index: 2 }, b)];
        if third {
            parts.push((Side { index: 3 }, hidden));
        }
        let children = act(&s, |d| {
            d.split_entity::<ShelfNames, _>(name, Role::Side, &parts)
        });
        (children, observe_ticket(&home, &reader, ticket, &runs))
    };
    let (_, baseline) = observe(false);
    let visible = holders(vec![a.id(), b.id()]);
    assert_eq!(
        baseline,
        (visible.clone(), 1, (visible.clone(), 2), (visible, 0))
    );
    s.branches().switch(fork).unwrap();
    reader.branches().switch(fork).unwrap();
    let (children, withheld) = observe(true);
    assert_eq!(baseline, withheld);
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Entity(private.id()),
            worth_query_host::grant_named(b"private"),
        )
    })
    .unwrap();
    assert_eq!(
        lookup(&home, &reader, ticket),
        (holders(vec![a.id(), b.id(), hidden.id()]), 2)
    );
    let [c, d] = std::array::from_fn(|_| shelf(&s, public, ""));
    act(&s, |w| {
        w.split_entity::<ShelfNames, _>(
            children[2],
            Role::Side,
            &[(Side { index: 4 }, c), (Side { index: 5 }, d)],
        )
    });
    assert_eq!(
        reader.pin().unwrap().output::<Follow>(ticket).unwrap(),
        Some(holders(vec![a.id(), b.id(), c.id(), d.id()]))
    );
    assert_eq!(runs.load(Ordering::Relaxed), 2);
}

#[test]
fn a_new_standing_waits_for_the_parcel_writer_to_finish_retiring_its_target() {
    let home = open(&RamDisk::new(), &Arc::default());
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let supplier = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let buyer = act(&s, |d| d.insert(Warehouse { revision: 1 }));
    let rack = shelf(&s, supplier, "whole=first");
    let holder = EntityRef::new(parcels_now(&s)[0]).unwrap();
    let item = s.pin().unwrap().named::<ParcelNames>(holder).unwrap();
    let (order, receipt) = s
        .act(Run::fresh(s.principal(), Stock {}), |d, _| {
            let order = d.insert(
                NewOrder {
                    buyer,
                    supplier,
                    item,
                }
                .build()?,
            )?;
            d.set(rack, Shelf::PARCELS, text(""))?;
            Ok(order)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        s.pin().unwrap().view(order).unwrap().state,
        NameStanding::Retired
    );
    // Place once, then the standing once, without an opening-head evaluation.
    assert_eq!(receipt.derived().evaluated, 2);
}

#[test]
fn two_buyers_follow_the_destination_holder_after_independent_emission() {
    use worth_query_ops::Picked;
    let home = open(&RamDisk::new(), &Arc::default());
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let supplier = act(&s, |d| d.insert(Warehouse { revision: 0 }));
    let rack = shelf(&s, supplier, "");
    let fork = s.branches().create("independent").unwrap();
    let buy = |branch| {
        s.branches().switch(branch).unwrap();
        act(&s, |d| d.set(rack, Shelf::PARCELS, text("whole=first")));
        let holder = EntityRef::new(parcels_now(&s)[0]).unwrap();
        let item = s.pin().unwrap().named::<ParcelNames>(holder).unwrap();
        let order = act(&s, |d| {
            let buyer = d.insert(Warehouse { revision: 1 })?;
            d.insert(
                NewOrder {
                    buyer,
                    supplier,
                    item,
                }
                .build()?,
            )
        });
        (order, holder)
    };
    let (imported, source) = buy(fork);
    let (local, destination) = buy(MAIN);
    assert_ne!(source, destination);
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(!review.fast_forward());
    assert!(review.conflicts().is_empty());
    s.branches().merge_branch(fork, None, None).unwrap();
    assert_eq!(parcels_now(&s), [destination.id()]);
    let pin = s.pin().unwrap();
    for order in [local, imported] {
        assert_eq!(
            pin.picked(order, Order::ITEM).unwrap(),
            Picked::Holder(destination)
        );
        let buyer = pin.view(order).unwrap().buyer;
        assert!(pin
            .broken_references::<ReferencesGate, _>(buyer)
            .unwrap()
            .is_empty());
    }
}

#[test]
fn reused_parent_key_across_subjects_starts_a_fresh_split() {
    use worth_query_ops::Picked;
    for keep_side in [false, true] {
        for position in 0..3 {
            let home = open(&RamDisk::new(), &Arc::default());
            let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
            let warehouse = act(&s, |d| d.insert(Warehouse { revision: 0 }));
            // Vary which allocated subject supplies the parent independently
            // of the order in which the plans are submitted.
            let mut racks =
                [0, 1, 2].map(|i| shelf(&s, warehouse, if i == position { "w=first" } else { "" }));
            racks.rotate_left(position);
            let plan = |entries: [&str; 3]| {
                act(&s, |d| {
                    for (rack, entry) in racks.into_iter().zip(entries) {
                        d.set(rack, Shelf::PARCELS, text(entry))?;
                    }
                    Ok(())
                })
            };
            let picks = || {
                parcels_now(&s)
                    .into_iter()
                    .map(|id| {
                        let target = s
                            .pin()
                            .unwrap()
                            .named::<ParcelNames>(EntityRef::new(id).unwrap())
                            .unwrap();
                        (target, watch(&s, warehouse, Some(target), None))
                    })
                    .collect::<Vec<_>>()
            };
            plan(["", "a<w#1", "b<w#2"]);
            let old = picks();
            assert_eq!(old.len(), 2);
            plan(["w=second", "", ""]);
            let second = picks()[0].1;
            plan(if keep_side {
                ["b<w#2", "a<w#1", ""]
            } else {
                ["", "a<w#1", "b<w#2"]
            });
            let pin = s.pin().unwrap();
            let Picked::Choose(parts) = pin.picked(second, Ticket::TARGET).unwrap() else {
                panic!("the replacement parent must split into its own two children")
            };
            assert_eq!(parts.len(), 2);
            for (name, ticket) in old {
                assert_eq!(pin.picked(ticket, Ticket::TARGET).unwrap(), Picked::Gone);
                assert!(parts
                    .iter()
                    .all(|&row| pin.named::<ParcelNames>(row).unwrap() != name));
            }
        }
    }
}
