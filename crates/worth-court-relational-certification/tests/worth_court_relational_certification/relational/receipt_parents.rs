//! A receipt's parents through the public facade and both wire codecs.

use serde::{Deserialize, Serialize};
use worth_relational::facade::history::{
    BranchId, CommitId, ReceiptParents, ReceiptParentsError, RelationalCommitReceipt,
};
use worth_relational::facade::identity::VersionId;

/// The stored shape before parents were checked.
#[derive(Serialize, Deserialize)]
struct UncheckedReceipt {
    commit_id: CommitId,
    version_id: VersionId,
    branch_id: BranchId,
    parents: Vec<CommitId>,
}

fn ids(values: &[u64]) -> Vec<CommitId> {
    values.iter().copied().map(CommitId).collect()
}

fn unchecked(parents: &[u64]) -> UncheckedReceipt {
    UncheckedReceipt {
        commit_id: CommitId(9),
        version_id: VersionId::new(9),
        branch_id: BranchId("main".to_owned()),
        parents: ids(parents),
    }
}

fn checked(parents: &[u64]) -> RelationalCommitReceipt {
    RelationalCommitReceipt {
        commit_id: CommitId(9),
        version_id: VersionId::new(9),
        branch_id: BranchId("main".to_owned()),
        parents: ReceiptParents::try_from(ids(parents)).unwrap(),
    }
}

fn read(parents: ReceiptParents) -> (Vec<u64>, Option<u64>, Option<u64>) {
    assert_eq!(parents.len(), parents.as_slice().len());
    assert_eq!(parents.is_empty(), parents.as_slice().is_empty());
    (
        parents.iter().map(|id| id.0).collect(),
        parents.mainline().map(|id| id.0),
        parents.merge_source().map(|id| id.0),
    )
}

#[test]
fn a_receipt_names_no_parent_one_parent_or_a_mainline_then_its_merge_source() {
    let (first, second) = (CommitId(7), CommitId(4));
    assert_eq!(read(ReceiptParents::empty()), (vec![], None, None));
    assert_eq!(
        read(ReceiptParents::single(first)),
        (vec![7], Some(7), None)
    );
    assert_eq!(
        read(ReceiptParents::merge(first, second).unwrap()),
        (vec![7, 4], Some(7), Some(4))
    );
    for admitted in [vec![], vec![7], vec![7, 4]] {
        let parents = ReceiptParents::try_from(ids(&admitted)).unwrap();
        assert_eq!(read(parents).0, admitted);
    }
}

#[test]
fn a_repeated_or_third_parent_is_refused_by_kind() {
    let duplicate = ReceiptParentsError::DuplicateParent {
        parent: CommitId(7),
    };
    assert_eq!(
        ReceiptParents::merge(CommitId(7), CommitId(7)),
        Err(duplicate)
    );
    assert_eq!(ReceiptParents::try_from(ids(&[7, 7])), Err(duplicate));
    for wide in [
        vec![7, 4, 2],
        vec![7, 4, 7],
        vec![7, 7, 7],
        vec![1, 2, 3, 4],
    ] {
        assert_eq!(
            ReceiptParents::try_from(ids(&wide)),
            Err(ReceiptParentsError::TooManyParents)
        );
    }
}

#[test]
fn distinct_world_parents_that_select_one_commit_are_recorded_once() {
    let shared = ReceiptParents::from_world_parents(CommitId(7), CommitId(7));
    assert_eq!(read(shared), (vec![7], Some(7), None));
    let distinct = ReceiptParents::from_world_parents(CommitId(7), CommitId(4));
    assert_eq!(read(distinct), (vec![7, 4], Some(7), Some(4)));
}

#[test]
fn checked_receipts_keep_the_unchecked_wire_bytes_in_both_codecs() {
    for parents in [&[][..], &[3], &[3, 5], &[5, 3], &[0, u64::MAX]] {
        let (receipt, stored) = (checked(parents), unchecked(parents));
        let json = serde_json::to_vec(&stored).unwrap();
        assert_eq!(serde_json::to_vec(&receipt).unwrap(), json);
        assert_eq!(
            serde_json::from_slice::<RelationalCommitReceipt>(&json).unwrap(),
            receipt
        );
        for packed in [
            rmp_serde::to_vec(&stored).unwrap(),
            rmp_serde::to_vec_named(&stored).unwrap(),
        ] {
            assert_eq!(
                rmp_serde::from_slice::<RelationalCommitReceipt>(&packed).unwrap(),
                receipt
            );
        }
        assert_eq!(
            rmp_serde::to_vec(&receipt).unwrap(),
            rmp_serde::to_vec(&stored).unwrap()
        );
    }
    assert_eq!(
        serde_json::to_string(&checked(&[3, 5])).unwrap(),
        r#"{"commit_id":9,"version_id":9,"branch_id":"main","parents":[3,5]}"#
    );
}

#[test]
fn malformed_parent_lists_are_refused_while_decoding() {
    for (parents, reason) in [
        (&[3, 3][..], "commit 3 is listed twice as a parent"),
        (&[3, 5, 8], "a commit has at most two parents"),
        (&[3, 5, 3], "a commit has at most two parents"),
        (&[3, 3, 5], "commit 3 is listed twice as a parent"),
    ] {
        let stored = unchecked(parents);
        let json = serde_json::to_vec(&stored).unwrap();
        let refused = serde_json::from_slice::<RelationalCommitReceipt>(&json).unwrap_err();
        assert!(refused.to_string().contains(reason), "{refused}");
        for packed in [
            rmp_serde::to_vec(&stored).unwrap(),
            rmp_serde::to_vec_named(&stored).unwrap(),
        ] {
            let refused = rmp_serde::from_slice::<RelationalCommitReceipt>(&packed).unwrap_err();
            assert!(refused.to_string().contains(reason), "{refused}");
        }
    }
    for literal in ["{}", "null", "3", r#"["3"]"#, "[-1]", "[[3]]", "[3"] {
        assert!(serde_json::from_str::<ReceiptParents>(literal).is_err());
    }
}

/// Every list of at most three commits over three ids, through every door.
/// `proofs/lean/semantic_git` replays the trace against its proved functions.
#[test]
fn every_door_agrees_with_the_definition_on_small_lists() {
    let mut lists: Vec<Vec<u64>> = vec![vec![]];
    for width in 1..=3usize {
        for code in 0..3usize.pow(width as u32) {
            lists.push(
                (0..width)
                    .map(|place| ((code / 3usize.pow(place as u32)) % 3 + 1) as u64)
                    .collect(),
            );
        }
    }
    assert_eq!(lists.len(), 40);
    let mut trace = String::new();
    let mut record = |door: &str, input: &[u64], returned: Option<ReceiptParents>| {
        let returned = returned.map(|parents| read(parents).0);
        let row = serde_json::json!({ "door": door, "input": input, "returned": returned });
        trace.push_str(&format!("{row}\n"));
        returned
    };
    for list in &lists {
        let distinct = list.iter().collect::<std::collections::BTreeSet<_>>().len();
        let expected = (list.len() <= 2 && distinct == list.len()).then(|| list.clone());
        let ordered = ReceiptParents::from_ordered(&ids(list)).ok();
        assert_eq!(record("from_ordered", list, ordered), expected);
        let decoded = serde_json::from_value(serde_json::json!(list)).ok();
        assert_eq!(record("decode", list, decoded), expected);
        if let [mainline, source] = list[..] {
            let (first, second) = (CommitId(mainline), CommitId(source));
            let merged = ReceiptParents::merge(first, second).ok();
            assert_eq!(record("merge", list, merged), expected);
            let projected = ReceiptParents::from_world_parents(first, second);
            let expected = expected.unwrap_or_else(|| vec![mainline]);
            assert_eq!(
                record("from_world_parents", list, Some(projected)),
                Some(expected)
            );
        }
    }
    if let Some(path) = std::env::var_os("WORTH_RECEIPT_PARENTS_TRACE") {
        std::fs::write(path, trace).unwrap();
    }
}
