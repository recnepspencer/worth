use super::*;

const LEAN_MODEL: &str =
    include_str!("../../../../../proofs/lean/RelationalSignal/PostCheckpointEquivalence.lean");

fn parse_lean_nat_list(name: &str) -> Vec<u64> {
    let start = LEAN_MODEL
        .find(&format!("def {name}"))
        .unwrap_or_else(|| panic!("missing Lean def {name}"));
    let body = &LEAN_MODEL[start..];
    let block = &body[..body.find("\n\n").unwrap_or(body.len())];
    block
        .split(":=")
        .nth(1)
        .unwrap()
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect()
}

#[test]
fn post_checkpoint_equivalence_matches_lean_vector() {
    let expected = parse_lean_nat_list("checkpointEquivVector");
    assert_eq!(expected.len(), 9);

    let warm_disk = RamDisk::new();
    let cold_disk = RamDisk::new();
    let warm_home = open_equiv(&warm_disk, Arc::default(), Arc::default());
    let cold_home = open_equiv(&cold_disk, Arc::default(), Arc::default());

    let (warm_admin_id, warm_admin) = grant_user(&warm_home, "admin", OWNER, &[SCOPE_A, SCOPE_B]);
    let (cold_admin_id, cold_admin) = grant_user(&cold_home, "admin", OWNER, &[SCOPE_A, SCOPE_B]);
    let (warm_a_id, _) = grant_user(&warm_home, "scope_a_reader", &[Ability::Read], &[SCOPE_A]);
    let (cold_a_id, _) = grant_user(&cold_home, "scope_a_reader", &[Ability::Read], &[SCOPE_A]);

    let seed = |sess: &Session<EquivProgram>| {
        sess.act::<EquivEdit, _>(Run::Fresh, sess.principal(), None, |d| {
            let p1 = d.in_scope(SCOPE_A).insert(EquivPart {
                area: box_at(0.0, 0.0, 0.0, 1.0),
                load: 5,
                cost: 1,
                doubled: 0,
            })?;
            let p2 = d.in_scope(SCOPE_B).insert(EquivPart {
                area: box_at(0.0, 0.0, 0.0, 1.0),
                load: 15,
                cost: 2,
                doubled: 0,
            })?;
            let p3 = d.in_scope(SCOPE_B).insert(EquivPart {
                area: box_at(50.0, 0.0, 0.0, 1.0),
                load: 15,
                cost: 3,
                doubled: 0,
            })?;
            Ok([p1, p2, p3])
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
    };

    let warm_parts = seed(&warm_admin);
    let cold_parts = seed(&cold_admin);
    drop(cold_admin);
    cold_home.checkpoint().unwrap();
    cold_home.close().unwrap();
    drop(cold_home);

    let cold_home = open_equiv(&cold_disk, Arc::default(), Arc::default());
    let cold_admin = cold_home.session(cold_admin_id).unwrap();

    for (sess, parts) in [(&warm_admin, warm_parts), (&cold_admin, cold_parts)] {
        sess.act::<EquivEdit, _>(Run::Fresh, sess.principal(), None, |d| {
            d.set(parts[0], EquivPart::LOAD, 11)?;
            d.set(parts[1], EquivPart::LOAD, 11)?;
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    }

    let observe = |home: &Home<EquivProgram>,
                   admin_id: EntityId,
                   reader_id: EntityId,
                   parts: [EntityRef<EquivPart>; 3]| {
        let admin = home.session(admin_id).unwrap().pin().unwrap();
        let reader_a = home.session(reader_id).unwrap().pin().unwrap();
        let v1 = admin.view(parts[0]).unwrap().load as u64;
        let pair_val = present(
            admin
                .pairs_of::<CheckClash>(parts[0])
                .unwrap()
                .complete()
                .unwrap()[0]
                .value(EquivClash::COMBINED_LOAD)
                .unwrap(),
        ) as u64;
        let scans = home
            .diagnostics()
            .settlement_stats::<QuadLoad>(None)
            .unwrap()
            .footprint_directory_scans;
        let vis_a = parts.iter().filter(|&&p| reader_a.view(p).is_ok()).count() as u64;
        let vis_all = parts.iter().filter(|&&p| admin.view(p).is_ok()).count() as u64;
        (v1, pair_val, scans, vis_a, vis_all)
    };

    let (w1, w2, ws, wa, _) = observe(&warm_home, warm_admin_id, warm_a_id, warm_parts);
    let (r1, r2, rs, ra, rall) = observe(&cold_home, cold_admin_id, cold_a_id, cold_parts);
    let observed = vec![w1, w2, ws, r1, r2, rs, wa, ra, rall];
    assert_eq!(observed, expected);
}
