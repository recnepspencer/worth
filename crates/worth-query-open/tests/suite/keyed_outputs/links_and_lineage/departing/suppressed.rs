//! Merged inputs can ask for less than the source had already made. What
//! only the source holds cannot be consumed on the target.
use super::*;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

const HOLD: u64 = 80;

/// Follows its departing slots, splitting only while the price allows it.
/// Mode 12 keeps the third part and reunites the others.
fn holding() -> World {
    let home =
        worth_query_open::HomeBuilder::<Shipping>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Pack>(|r, id, rows| {
                let mode = r.read_field(id, Order::MODE)?;
                let price = r.read_field(id, Order::PRICE)?;
                let package = |part| NewPackage { part, price };
                let prior = r.departing::<Package>()?;
                let whole = mode != 0 && (mode == 1 || price >= HOLD);
                let held: Vec<_> = prior.iter().map(|p| *p.key()).collect();
                match (whole, held.as_slice()) {
                    (true, []) => {
                        let slot = rows.put(PlanKey::word("whole"), package(0))?;
                        rows.name(
                            slot,
                            NamePlan::renewable_birth::<Names>(&PlanKey::word("shipment")),
                        )?;
                    }
                    (true, [one]) => drop(rows.put(*one, package(0))?),
                    (true, parts) => {
                        let slot = rows.put(PlanKey::word("joined"), package(0))?;
                        rows.name(slot, NamePlan::merge(parts))?;
                    }
                    (false, [one]) if mode > 1 => {
                        for index in 1..=mode {
                            let slot = rows.put(PlanKey::number(index), package(index))?;
                            rows.name(
                                slot,
                                NamePlan::split::<Names, _>(*one, Role::Side, Side { index }),
                            )?;
                        }
                    }
                    (false, [a, b, c]) if mode == 12 => {
                        let slot = rows.put(PlanKey::word("pair"), package(1))?;
                        rows.name(slot, NamePlan::merge(&[*a, *b]))?;
                        rows.put(*c, package(3))?;
                    }
                    (false, _) if mode > 1 => {
                        for p in &prior {
                            rows.put(*p.key(), package(p.field(Package::PART)?))?;
                        }
                    }
                    _ => {}
                }
                Ok(mode)
            })
            .bind_producer::<Contents>(|r, id| {
                Ok(r.read_field(id, Package::PART)?.to_be_bytes().to_vec())
            })
            .bind_producer::<Total>(|r, id| Ok(r.read_field(id, Order::MODE)?))
            .open()
            .unwrap()
            .0;
    start_with(home, 1)
}

pub(super) fn merged(w: &World, source: worth_query_host::BranchId) -> Vec<History> {
    let b = w.s.branches();
    let review = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert!(!review.fast_forward());
    let shown = review.with_candidate(|v| histories(v)).unwrap();
    b.ref_transaction().unwrap().land(review, None).unwrap();
    assert_eq!(current(&w.s), shown);
    shown
}

#[test]
fn a_held_whole_survives_parts_the_source_still_holds() {
    for steps in [&[2][..], &[3], &[3, 12]] {
        let w = holding();
        let original = current(&w.s);
        let source = w.fork();
        for &mode in steps {
            w.mode(mode).unwrap();
        }
        assert!(current(&w.s).len() > 1);
        w.s.branches().switch(MAIN).unwrap();
        w.price(HOLD);
        assert_eq!(merged(&w, source), original);
        w.price(HOLD + 1);
        assert_eq!(current(&w.s), original);
    }
}

#[test]
fn a_retired_root_returns_when_the_split_of_its_restoration_is_held() {
    let w = holding();
    let original = current(&w.s);
    w.mode(0).unwrap();
    let source = w.fork();
    w.mode(1).unwrap();
    w.mode(2).unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.price(HOLD);
    assert_eq!(merged(&w, source), original);
}

#[test]
fn a_partial_reunion_lands_beside_the_part_it_left_alone() {
    let w = holding();
    let source = w.fork();
    w.mode(3).unwrap();
    w.mode(12).unwrap();
    let expected = current(&w.s);
    assert_eq!(expected.len(), 2);
    w.s.act(Run::fresh(Ship {
        ops: worth_query_decl::BoundedVec::new(vec![
            ShipOp::RelateReserved {
                manifest: w.manifest,
                package: expected[0].entity,
            },
            ShipOp::RelateNote {
                manifest: w.manifest,
                package: expected[1].entity,
            },
        ])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.price(72);
    assert_eq!(merged(&w, source), expected);
    let pin = w.s.pin().unwrap();
    assert!(pin
        .edge::<Reserved>(w.manifest, expected[0].entity)
        .unwrap());
    assert!(pin.edge::<Note>(w.manifest, expected[1].entity).unwrap());
}

#[test]
fn the_target_keeps_its_own_split_of_a_whole_the_source_reunited() {
    let w = holding();
    let source = w.fork();
    w.mode(2).unwrap();
    w.mode(1).unwrap();
    assert_eq!(current(&w.s)[0].parents.len(), 2);
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    w.mode(2).unwrap();
    let parts = current(&w.s);
    assert_eq!(merged(&w, source), parts);
}
