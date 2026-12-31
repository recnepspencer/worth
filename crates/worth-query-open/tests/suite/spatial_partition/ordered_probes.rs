use super::*;
use worth_query_ops::OpsCommittedExt;

#[test]
fn an_empty_ordered_probe_retries_only_when_the_racing_write_enters_its_floor() {
    for (destination, expected) in [(1, vec![0]), (2, vec![0, 1])] {
        let home = open(&RamDisk::new(), Calls::default());
        let author = principal(&home, "editor", EDITOR);
        let editor = home.session(author).unwrap();
        let (building, moving) = edit(&editor, |d| {
            Ok((d.insert(Building { address: 17 })?, d.insert(zone(3, 5))?))
        });
        let query = IndexProbe::overlapping_in(2_u64, zone(2, 5).span).unwrap();
        let mut answers = Vec::new();
        let (_, commit) = editor
            .act(Run::fresh(author, Edit {}), |d, _| {
                d.edit_ordered(
                    &[()],
                    |v, _| Ok::<_, Error>(v.probe::<FloorZones>(&query)?.len()),
                    |_, count| {
                        answers.push(count);
                        Ok(())
                    },
                )?;
                if answers.len() == 1 {
                    edit(&home.session(author)?, |other| {
                        other.set(moving, Zone::FLOOR, destination)
                    });
                }
                d.set(building, Building::ADDRESS, 18)
            })
            .and_then(Acted::executed)
            .unwrap();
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
