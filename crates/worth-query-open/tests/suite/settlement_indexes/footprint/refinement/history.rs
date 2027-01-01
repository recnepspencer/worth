use super::*;

fn endpoints(s: &Session<Layout>, ids: &[Id], x: f64) -> DerivedReport {
    s.observe_publication(|session| {
        session.act(Edit::ops(vec![
            TimetableOp::SetBookingArea {
                booking: ids[1],
                area: area(x),
            },
            TimetableOp::SetBookingArea {
                booking: ids[3],
                area: area(x),
            },
        ]))
    })
    .map(|(made, receipt)| (made, receipt.unwrap()))
    .unwrap()
    .1
    .derived()
}

#[test]
fn only_the_selected_head_supplies_a_clean_intermediate_after_recovery() {
    for moves in 0..=2 {
        let disk = RamDisk::new();
        let home = layout(&disk, 8, 3, Arc::default(), 1);
        let (s, ids, _) = seed(&home, 3);
        let who = s.principal();
        let fork = s.branches().create("unscaled").unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        change(&s, ids[0], false, true).unwrap();
        if moves > 0 {
            s.history().undo(&s.branch_head().unwrap()).unwrap();
        }
        if moves > 1 {
            s.history().redo(&s.branch_head().unwrap()).unwrap();
        }
        drop(s);
        drop(home);
        let expected = if moves == 1 { 1 } else { 2 };
        // The middle rank has no edit. Only its persisted [5,6] posting
        // can connect [4,5] and [6,7] after the spacing change.
        for x in [1., 2.] {
            let counts = Arc::<Counts>::default();
            let home = layout(&disk, 8, 3, counts.clone(), 1);
            let s = home.session(who).unwrap();
            counts.layers.store(0, SeqCst);
            let report = endpoints(&s, &ids, x);
            assert_eq!(report.dag_waves, expected);
            assert_eq!(report.dag_nodes_executed, 2);
            assert_eq!(counts.layers.load(SeqCst), 2);
            s.branches().switch(fork).unwrap();
            assert_eq!(endpoints(&s, &ids, x).dag_waves, 1);
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        }
    }
}

#[test]
fn a_new_projection_version_rebuilds_clean_postings_before_planning() {
    let disk = RamDisk::new();
    let home = layout(&disk, 8, 3, Arc::default(), 1);
    let (s, ids, _) = seed(&home, 3);
    let who = s.principal();
    change(&s, ids[0], false, true).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let counts = Arc::<Counts>::default();
    let home = layout(&disk, 8, 3, counts.clone(), 3);
    let s = home.session(who).unwrap();
    assert_eq!(endpoints(&s, &ids, 1.).dag_waves, 2);
    assert_eq!(counts.layers.load(SeqCst), 6);
}

#[test]
fn a_disjoint_declaration_discovers_a_clean_same_stage_predecessor() {
    for workers in [1, 8] {
        let disk = RamDisk::new();
        let home = layout(&disk, workers, 2, Arc::default(), 1);
        let (s, ids, _) = seed(&home, 2);
        change(&s, ids[0], true, true).unwrap();
        let who = s.principal();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop(s);
        drop(home);
        let home = layout(&disk, workers, 2, Arc::default(), 2);
        let s = home.session(who).unwrap();
        let result = s.act(Edit::one(TimetableOp::SetBookingArea {
            booking: ids[2],
            area: area(14.),
        }));
        result.unwrap();
        assert_eq!(observe(&s, &ids), [8, 9, 4]);
    }
}

#[test]
fn mixed_origin_edits_survive_history_moves_and_recovery() {
    for seed_bits in 0..64 {
        let disk = RamDisk::new();
        let home = layout(&disk, 1, 2, Arc::default(), 1);
        let (s, ids, _) = seed(&home, 2);
        let who = s.principal();
        let (mut resized, mut rotated) = (false, false);
        let mut expected = [0, 3, 2];
        for step in 0..6 {
            let turn = seed_bits & (1 << step) != 0;
            let toggle = if turn { &mut rotated } else { &mut resized };
            *toggle = !*toggle;
            let previous = expected;
            change(&s, ids[0], turn, *toggle).unwrap();
            expected = match (rotated, resized) {
                (true, _) => [8, 9, 3],
                (false, true) => [4, 5, 3],
                (false, false) => [0, 3, 2],
            };
            assert_eq!(observe(&s, &ids), expected, "seed {seed_bits} step {step}");
            if step == 2 {
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            }
            if step == 4 {
                s.history().undo(&s.branch_head().unwrap()).unwrap();
                assert_eq!(observe(&s, &ids), previous, "undo seed {seed_bits}");
                s.history().redo(&s.branch_head().unwrap()).unwrap();
                assert_eq!(observe(&s, &ids), expected, "redo seed {seed_bits}");
            }
        }
        drop(s);
        drop(home);
        let home = layout(&disk, 1, 2, Arc::default(), 1);
        let s = home.session(who).unwrap();
        assert_eq!(observe(&s, &ids), expected, "replay seed {seed_bits}");
    }
}
