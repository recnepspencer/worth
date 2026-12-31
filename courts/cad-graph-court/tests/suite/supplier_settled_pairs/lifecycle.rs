//! Dynamic child-node lifecycle regressions:
//! 1. Moving a left anchor across clusters preserves surviving child tracking.
//! 2. Undoing a child insertion preserves branch derived history and retires
//!    pre-existing witnessed rows on subsequent anchor moves.

use super::*;
use worth_query_ops::{OpsReadExt, PairQuery};

#[test]
fn moving_anchor_across_clusters_preserves_surviving_pair_child_tracking() {
    let disk = RamDisk::new();
    let trace = PairTrace::default();
    let home = open_cad_pairs(&disk, &trace);
    let (_, admin) = grant_user(&home, "integrator", ADMIN_RIGHTS, &ALL_SUPPLIERS);

    let (anchor, partner) = admin
        .act(Run::fresh(admin.principal(), CadPairEdit {}), |d, _| {
            let anchor = d.in_scope(SUPPLIER_A).insert(AnchorPart {
                bounds: cube(0.0, 0.0, 0.0, 5.0),
                tolerance_um: 50,
                rework_cost: 100,
            })?;
            let partner = d.in_scope(SUPPLIER_B).insert(PartnerPart {
                bounds: cube(1.0, 1.0, 1.0, 2.0),
                clearance_um: 120,
                unit_cost: 30,
            })?;
            Ok((anchor, partner))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;

    let read_margin = |sess: &Session<CadPairProgram>| -> Vec<(EntityId, i64, i64)> {
        let pin = sess.pin().unwrap();
        pin.pairs::<CheckFit>(PairQuery::Left(anchor))
            .unwrap()
            .complete()
            .unwrap()
            .into_iter()
            .map(|(_, row)| {
                let right = present(row.value(FitCheck::RIGHT).unwrap()).id();
                let margin = present(row.value(FitCheck::MARGIN_UM).unwrap());
                let cost = match present(row.value(FitCheck::MITIGATION_COST).unwrap()) {
                    Detailed::Computed(v) => v,
                    other => panic!("expected Detailed::Computed, got {other:?}"),
                };
                (right, margin, cost)
            })
            .collect()
    };

    assert_eq!(read_margin(&admin), vec![(partner.id(), 70, 200)]);

    // Move anchor to another scope (different cluster) while keeping its bounds overlapping partner.
    admin
        .act(Run::fresh(admin.principal(), CadPairEdit {}), |d, _| {
            d.move_scope(anchor, SUPPLIER_C)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read_margin(&admin), vec![(partner.id(), 70, 200)]);

    // Edit the surviving partner's open and detail fields: child nodes must still track it.
    admin
        .act(Run::fresh(admin.principal(), CadPairEdit {}), |d, _| {
            d.set(partner, PartnerPart::CLEARANCE_UM, 250)?;
            d.set(partner, PartnerPart::UNIT_COST, 80)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read_margin(&admin), vec![(partner.id(), 200, 380)]);
}

#[test]
fn undoing_child_insertion_retains_history_and_retires_prior_witnessed_rows() {
    let disk = RamDisk::new();
    let trace = PairTrace::default();
    let home = open_cad_pairs(&disk, &trace);
    let (_, admin) = grant_user(&home, "integrator", ADMIN_RIGHTS, &ALL_SUPPLIERS);

    // Commit 1: anchor A + partner C overlapping A -> settles FitCheck(A, C).
    let (anchor, partner_c) = admin
        .act(Run::fresh(admin.principal(), CadPairEdit {}), |d, _| {
            let anchor = d.in_scope(SUPPLIER_A).insert(AnchorPart {
                bounds: cube(0.0, 0.0, 0.0, 5.0),
                tolerance_um: 10,
                rework_cost: 20,
            })?;
            let partner_c = d.in_scope(SUPPLIER_B).insert(PartnerPart {
                bounds: cube(1.0, 1.0, 1.0, 2.0),
                clearance_um: 60,
                unit_cost: 15,
            })?;
            Ok((anchor, partner_c))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;

    let partners_of_anchor = |sess: &Session<CadPairProgram>| -> Vec<EntityId> {
        let pin = sess.pin().unwrap();
        let mut ids: Vec<_> = pin
            .pairs::<CheckFit>(PairQuery::Left(anchor))
            .unwrap()
            .complete()
            .unwrap()
            .into_iter()
            .map(|(_, row)| present(row.value(FitCheck::RIGHT).unwrap()).id())
            .collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(partners_of_anchor(&admin), vec![partner_c.id()]);

    // Commit 2: add overlapping partner B (child birth on existing anchor A).
    let partner_b = admin
        .act(Run::fresh(admin.principal(), CadPairEdit {}), |d, _| {
            d.in_scope(SUPPLIER_C).insert(PartnerPart {
                bounds: cube(1.0, 1.0, 1.0, 2.0),
                clearance_um: 90,
                unit_cost: 25,
            })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;

    let mut both = vec![partner_c.id(), partner_b.id()];
    both.sort_unstable();
    assert_eq!(partners_of_anchor(&admin), both);

    // Undo Commit 2: only FitCheck(A, C) remains, and derived head stays intact.
    admin.history().undo(&admin.branch_head().unwrap()).unwrap();
    assert_eq!(partners_of_anchor(&admin), vec![partner_c.id()]);

    // Commit 3: move A away from C -> FitCheck(A, C) must be retired completely.
    admin
        .act(Run::fresh(admin.principal(), CadPairEdit {}), |d, _| {
            d.set(anchor, AnchorPart::BOUNDS, cube(500.0, 500.0, 500.0, 1.0))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        partners_of_anchor(&admin).is_empty(),
        "prior witnessed pair FitCheck(A, C) must retire after undo + anchor move"
    );
}
