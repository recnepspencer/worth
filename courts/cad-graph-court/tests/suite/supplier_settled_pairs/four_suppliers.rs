use super::*;
use worth_query_ops::{OpsReadExt, PairQuery};

#[test]
fn four_supplier_cad_assembly_isolates_pair_settlement_and_disclosure_across_checkpoint() {
    let warm_disk = RamDisk::new();
    let cold_disk = RamDisk::new();
    let warm_trace = PairTrace::default();
    let cold_trace = PairTrace::default();
    let warm_home = open_cad_pairs(&warm_disk, &warm_trace);
    let cold_home = open_cad_pairs(&cold_disk, &cold_trace);

    let setup = |home: &Home<CadPairProgram>| {
        let (int_id, integrator) = grant_user(home, "integrator", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let (a_id, _) = grant_user(home, "sup_a", &[Ability::Read], &[SUPPLIER_A]);
        let (ab_id, _) = grant_user(
            home,
            "sup_ab_no_cost",
            &[Ability::Read],
            &[SUPPLIER_A, SUPPLIER_B],
        );
        let (ac_id, _) = grant_user(
            home,
            "sup_ac_full",
            &[Ability::Read, Ability::ReadSensitive],
            &[SUPPLIER_A, SUPPLIER_C],
        );
        let parts = integrator
            .act(
                Run::fresh(integrator.principal(), CadPairEdit {}),
                |d, _| {
                    let anchor = d.in_scope(SUPPLIER_A).insert(AnchorPart {
                        bounds: cube(0.0, 0.0, 0.0, 5.0),
                        tolerance_um: 25,
                        rework_cost: 500,
                    })?;
                    let p_a = d.in_scope(SUPPLIER_A).insert(PartnerPart {
                        bounds: cube(1.0, 1.0, 1.0, 1.0),
                        clearance_um: 40,
                        unit_cost: 10,
                    })?;
                    let p_b = d.in_scope(SUPPLIER_B).insert(PartnerPart {
                        bounds: cube(2.0, 1.0, 1.0, 1.0),
                        clearance_um: 60,
                        unit_cost: 20,
                    })?;
                    let p_c = d.in_scope(SUPPLIER_C).insert(PartnerPart {
                        bounds: cube(3.0, 1.0, 1.0, 1.0),
                        clearance_um: 80,
                        unit_cost: 30,
                    })?;
                    let p_d = d.in_scope(SUPPLIER_D).insert(PartnerPart {
                        bounds: cube(4.0, 1.0, 1.0, 1.0),
                        clearance_um: 100,
                        unit_cost: 40,
                    })?;
                    Ok((anchor, [p_a, p_b, p_c, p_d]))
                },
            )
            .and_then(Acted::executed)
            .unwrap()
            .0;
        ([a_id, ab_id, ac_id, int_id], parts)
    };

    let (warm_users, (warm_anchor, warm_parts)) = setup(&warm_home);
    let (cold_users, (cold_anchor, cold_parts)) = setup(&cold_home);
    assert_eq!((warm_anchor, warm_parts), (cold_anchor, cold_parts));

    worth_query_ops::OpsHome::new(&cold_home)
        .checkpoint()
        .unwrap();
    cold_home.close().unwrap();
    drop(cold_home);
    let cold_home = open_cad_pairs(&cold_disk, &cold_trace);

    warm_trace.take();
    cold_trace.take();

    let warm_before = worth_query_ops::OpsHome::new(&warm_home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    let cold_before = worth_query_ops::OpsHome::new(&cold_home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    for (home, int_id, parts) in [
        (&warm_home, warm_users[3], warm_parts),
        (&cold_home, cold_users[3], cold_parts),
    ] {
        let sess = home.session(int_id).unwrap();
        sess.act(Run::fresh(sess.principal(), CadPairEdit {}), |d, _| {
            d.set(parts[2], PartnerPart::CLEARANCE_UM, 125)
        })
        .and_then(Acted::executed)
        .unwrap();
    }

    let warm_after = worth_query_ops::OpsHome::new(&warm_home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    let cold_after = worth_query_ops::OpsHome::new(&cold_home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    assert_eq!(
        warm_trace.take().0,
        vec![(warm_anchor.id(), warm_parts[2].id())]
    );
    assert_eq!(
        cold_trace.take().0,
        vec![(cold_anchor.id(), cold_parts[2].id())]
    );
    assert_eq!(
        warm_after.pair_evaluations - warm_before.pair_evaluations,
        1
    );
    assert_eq!(
        cold_after.pair_evaluations - cold_before.pair_evaluations,
        1
    );
    assert_eq!(warm_after.replayed_sibling_reads, 0);
    assert_eq!(cold_after.replayed_sibling_reads, 0);

    let inspect =
        |home: &Home<CadPairProgram>, users: [EntityId; 4], anchor: EntityRef<AnchorPart>| {
            let view = |who: EntityId| {
                let pin = home.session(who).unwrap().pin().unwrap();
                let mut rows: Vec<_> = pin
                    .pairs::<CheckFit>(PairQuery::Left(anchor))
                    .unwrap()
                    .complete()
                    .unwrap()
                    .into_iter()
                    .map(|(_, row)| {
                        (
                            present(row.value(FitCheck::RIGHT).unwrap()).id(),
                            present(row.value(FitCheck::MARGIN_UM).unwrap()),
                            row.value(FitCheck::MITIGATION_COST).unwrap(),
                        )
                    })
                    .collect();
                rows.sort_by_key(|(id, _, _)| *id);
                rows
            };
            (
                view(users[0]),
                view(users[1]),
                view(users[2]),
                view(users[3]),
            )
        };

    let warm_views = inspect(&warm_home, warm_users, warm_anchor);
    let cold_views = inspect(&cold_home, cold_users, cold_anchor);
    assert_eq!(warm_views, cold_views);

    assert_eq!(warm_views.0.len(), 1);
    assert_eq!(warm_views.0[0].0, warm_parts[0].id());
    assert_eq!(warm_views.1.len(), 2);
    assert!(warm_views
        .1
        .iter()
        .all(|(_, _, c)| *c == Disclosed::Withheld));
    assert_eq!(warm_views.2.len(), 2);
    let c_row = warm_views
        .2
        .iter()
        .find(|(id, _, _)| *id == warm_parts[2].id())
        .unwrap();
    assert_eq!(c_row.1, 100);
    assert_eq!(c_row.2, Disclosed::Present(Detailed::Computed(630)));
    assert_eq!(warm_views.3.len(), 4);
}
