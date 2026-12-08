//! Occurrence decisions for persistent names across a merge.
use std::collections::BTreeSet;

use worth_merge::{decide_naming, NamingVerdict};

#[test]
fn every_naming_verdict_is_reachable_and_opposed_amendments_conflict() {
    let mut reached = BTreeSet::new();
    for mask in 0..32 {
        let [target, source, same, target_amend, source_amend] =
            [1, 2, 4, 8, 16].map(|bit| (mask & bit) != 0);
        let verdict = decide_naming(target, source, same, target_amend, source_amend);
        reached.insert(format!("{verdict:?}"));
        if same {
            assert_eq!(
                verdict,
                NamingVerdict::ReconcileFields,
                "one lineage merges its fields"
            );
        }
    }
    assert_eq!(
        reached.len(),
        4,
        "keep, carry, reconcile and conflict are all reachable"
    );
    assert_eq!(
        decide_naming(false, true, false, true, false),
        NamingVerdict::Conflict
    );
    assert_eq!(
        decide_naming(true, true, true, false, false),
        NamingVerdict::ReconcileFields
    );
}
