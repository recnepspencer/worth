//! Stabbing an interval index finds exactly the intervals holding a point.
use worth_ptree::{Error, HeapNodeStore, Interval, IntervalIndex};

use crate::Seed;

#[test]
fn stabbing_matches_a_scan_and_skips_disjoint_subtrees() {
    let mut index = IntervalIndex::new(HeapNodeStore::new());
    let mut intervals = Vec::new();
    let mut seed = Seed(0x57ab);
    for id in 0..3_000u32 {
        let lower = seed.below(100_000) as i64;
        let upper = lower + seed.below(if id % 100 == 0 { 50_000 } else { 200 }) as i64;
        let Ok(inserted) = index.insert(id, Interval::new(lower, upper).unwrap());
        index = inserted;
        intervals.push((id, lower, upper));
    }
    for (id, lower, _) in intervals.iter().filter(|(id, _, _)| id % 3 == 0) {
        let Ok(removed) = index.remove(*id, *lower);
        index = removed;
    }
    intervals.retain(|(id, _, _)| id % 3 != 0);
    for _ in 0..200 {
        let point = seed.below(160_000) as i64;
        let mut found = Vec::new();
        let Ok(_entered) = index.stab(&point, |id, _, _| found.push(*id));
        found.sort_unstable();
        let mut expected: Vec<u32> = intervals
            .iter()
            .filter(|(_, lower, upper)| *lower <= point && point <= *upper)
            .map(|(id, _, _)| *id)
            .collect();
        expected.sort_unstable();
        assert_eq!(found, expected, "point {point}");
    }
    assert_eq!(
        index.stab(&1_000_000, |_, _, _| {}),
        Ok(0),
        "past every interval"
    );
}

#[test]
fn an_inverted_interval_is_refused() {
    assert_eq!(Interval::new(5, 4), Err(Error::InvertedInterval));
    assert_eq!(
        Interval::new(4, 4).map(|interval| (*interval.lower(), *interval.upper())),
        Ok((4, 4))
    );
}
