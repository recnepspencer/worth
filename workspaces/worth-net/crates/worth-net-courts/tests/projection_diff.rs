use std::collections::BTreeMap;

use worth_net::facade::ProjectionDiffer;

#[test]
fn unchanged_disclosure_spends_no_peer_sequence() {
    let view = BTreeMap::from([(1, "first"), (2, "second")]);
    let diff = ProjectionDiffer::between(&view, &view);
    assert!(diff.is_empty());
    assert_eq!(diff.next_peer_seq(u64::MAX), Some(u64::MAX));
}

#[test]
fn disclosure_loss_withdraws_keys_and_only_visible_changes_spend_sequence() {
    let previous = BTreeMap::from([(1, "removed"), (3, "same"), (5, "before"), (7, "narrowed")]);
    let next = BTreeMap::from([(2, "new"), (3, "same"), (5, "after"), (8, "new")]);
    let diff = ProjectionDiffer::between(&previous, &next);
    assert_eq!(diff.upserts, [(&2, &"new"), (&5, &"after"), (&8, &"new")]);
    assert_eq!(diff.withdraws, [&1, &7]);
    assert_eq!(diff.next_peer_seq(24), Some(25));
    assert_eq!(diff.next_peer_seq(u64::MAX), None);
}

#[test]
fn diff_is_empty_exactly_when_disclosed_views_are_equal() {
    let views: Vec<BTreeMap<_, _>> = (0..81)
        .map(|mut encoding| {
            (1..=4)
                .filter_map(|key| {
                    let row = encoding % 3;
                    encoding /= 3;
                    (row > 0).then_some((key, row))
                })
                .collect()
        })
        .collect();
    for previous in &views {
        for next in &views {
            let diff = ProjectionDiffer::between(previous, next);
            let upserts: Vec<_> = next
                .iter()
                .filter(|(key, row)| previous.get(key).is_none_or(|old| old != *row))
                .collect();
            let withdraws: Vec<_> = previous
                .keys()
                .filter(|key| !next.contains_key(key))
                .collect();
            assert_eq!(diff.upserts, upserts);
            assert_eq!(diff.withdraws, withdraws);
            assert_eq!(diff.is_empty(), previous == next);
        }
    }
}
