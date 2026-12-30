use super::*;
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_host::Reading;

#[test]
fn persisted_resolution_follows_split_reunion_and_retirement_without_reading_row_fields() {
    let disk = RamDisk::new();
    let w = setup(&disk, &["whole=first", "", ""]);
    let held = w.name(0, "whole");
    let key = held.id().to_bytes();
    let reading = Reading::for_rows(&key, &[]).with_dynamic_reads();
    let check = |expected: &[EntityId], executions| {
        let pin = w.s.pin().unwrap();
        let before = w.home.reading_stats::<Locate>(&pin, None).unwrap();
        let count = w
            .home
            .save::<Locate>(&pin, reading, |r, _| {
                let mut found = match r.resolve_name(held, NameSelection::AllDescendants)? {
                    ResolvedName::Exact(id) => vec![id],
                    ResolvedName::Plural(ids) => ids,
                    ResolvedName::Retired { .. } => Vec::new(),
                    ResolvedName::Ambiguous { .. } => panic!("plural selection"),
                };
                found.sort();
                assert_eq!(found, expected);
                Ok(found.len() as u64)
            })
            .unwrap();
        assert_eq!(count, expected.len() as u64);
        assert_eq!(
            w.home
                .reading_stats::<Locate>(&pin, None)
                .unwrap()
                .since(before)
                .unwrap()
                .executions,
            executions
        );
    };
    let whole = w.parcel(0, "whole").id();
    check(&[whole], 1);
    check(&[whole], 0);
    w.plan(&[(2, "other=second")]).unwrap();
    check(&[whole], 0);
    w.plan(&[(0, "left<whole#1"), (1, "right<whole#2")])
        .unwrap();
    let left = w.parcel(0, "left").id();
    let right = w.parcel(1, "right").id();
    let mut halves = [left, right];
    halves.sort();
    check(&halves, 1);
    w.s.pin()
        .unwrap()
        .ask_once::<Locate>(reading.inputs(b"side"), |r, _| {
            assert_eq!(
                r.resolve_side::<ParcelNames, _>(held, Role::Side, &Side { index: 1 })?,
                ResolvedName::Exact(left)
            );
            Ok(1)
        })
        .unwrap();
    w.plan(&[(0, "joined<left+right"), (1, "")]).unwrap();
    check(&[w.parcel(0, "joined").id()], 1);
    w.plan(&[(0, "")]).unwrap();
    check(&[], 1);
    check(&[], 0);
}
