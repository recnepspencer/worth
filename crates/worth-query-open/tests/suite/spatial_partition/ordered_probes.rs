use super::*;

#[test]
fn an_empty_ordered_probe_retries_only_when_the_racing_write_enters_its_floor() {
    for (destination, expected) in [(1, vec![0]), (2, vec![0, 1])] {
        let hooks = MapHooks::default();
        let home = open_with_hooks(&RamDisk::new(), Calls::default(), hooks.clone());
        let author = principal(&home, "editor", EDITOR);
        let editor = home.session(author).unwrap();
        let seeded = edit(
            &editor,
            vec![
                MapOp::InsertBuilding { address: 17 },
                MapOp::InsertZone { floor: 3, wing: 5 },
            ],
        );
        let (building, moving) = (seeded.buildings[0], seeded.zones[0]);
        let answers = Arc::new(Mutex::new(Vec::new()));
        {
            let answers = answers.clone();
            let home = home.clone();
            *hooks.on_probe.lock().unwrap() = Some(Box::new(move |count| {
                let mut log = answers.lock().unwrap();
                log.push(count);
                if log.len() == 1 {
                    edit(
                        &home.session(author)?,
                        vec![MapOp::SetZoneFloor {
                            zone: moving,
                            floor: destination,
                        }],
                    );
                }
                Ok(())
            }));
        }
        let (_, commit) = editor
            .observe_publication(|session| {
                session.act_ephemeral(Edit {
                    ops: worth_query_decl::BoundedVec::new(vec![MapOp::ProbeFloorZonesAndHook {
                        floor: 2,
                        building,
                        address: 18,
                    }])
                    .unwrap(),
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        *hooks.on_probe.lock().unwrap() = None;
        let answers = answers.lock().unwrap().clone();
        assert_eq!(answers, expected);
        assert_eq!(usize::from(commit.attempts()), expected.len());
    }
}

#[test]
fn closed_overlap_agrees_across_probes_wakes_memos_publication_and_footprints() {
    // Each row compares with [0, 10]³ on floor one.
    let mut failures = Vec::new();
    for (case, floor, min, max, hit) in [
        ("face", 1, [10., 2., 2.], [12.; 3], true),
        ("edge", 1, [10., 10., 2.], [12.; 3], true),
        ("corner", 1, [10.; 3], [12.; 3], true),
        ("zero thickness", 1, [5.; 3], [5., 8., 8.], true),
        (
            "one step apart",
            1,
            [10_f64.next_up(), 2., 2.],
            [12.; 3],
            false,
        ),
        ("negative zero", 1, [-1.; 3], [-0.0; 3], true),
        ("other floor", 2, [0.; 3], [10.; 3], false),
    ] {
        for (door, observed) in overlap::observe(floor, min, max) {
            if observed != u64::from(hit) {
                failures.push(format!("{case} via {door} expected {hit}, got {observed}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
