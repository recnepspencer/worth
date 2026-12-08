//! Where a merge stands across chains of reverts, and that a landing records
//! what made its commit in the same record, once.
use super::ledger::CustodyLedger;
use super::ledger_tests::{opened, principal, record};
use super::occurrences::HomeMergeOccurrence as Occurrence;
use super::record::CustodyRecord;
use super::vocabulary::*;
use super::HomeBranchCustodyDenial as Denial;
use HomeCommitProvenanceKind as Kind;

fn made(commit: u64, kind: Kind, origin: u64) -> CustodyRecord {
    CustodyRecord::Provenance(HomeCommitProvenance {
        branch: 1,
        revision: commit,
        commit,
        kind,
        origin,
    })
}

fn merged_then_undone() -> CustodyLedger {
    let mut ledger = CustodyLedger::default();
    record(&mut ledger, made(10, Kind::Merge, 60)).unwrap();
    assert_eq!(ledger.occurrence(1, 10), Some(Occurrence::Active));
    record(&mut ledger, made(11, Kind::Revert, 10)).unwrap();
    assert_eq!(
        ledger.occurrence(1, 10),
        Some(Occurrence::Undone { undo_commit: 11 })
    );
    ledger
}

#[test]
fn reverting_a_reapplied_merge_undoes_it_again() {
    let mut ledger = merged_then_undone();
    record(&mut ledger, made(12, Kind::Reapply, 11)).unwrap();
    assert_eq!(
        ledger.occurrence(1, 10),
        Some(Occurrence::Reapplied { reapply_commit: 12 })
    );
    assert!(ledger.undone_merges(1).is_empty());
    // The reapplication carries the merge now: reverting it takes it away.
    record(&mut ledger, made(13, Kind::Revert, 12)).unwrap();
    assert_eq!(
        ledger.occurrence(1, 10),
        Some(Occurrence::Undone { undo_commit: 13 })
    );
    let undone = ledger.undone_merges(1);
    assert_eq!((undone[0].0.commit, undone[0].1), (10, 13));
}

#[test]
fn reverting_the_revert_of_an_undo_undoes_the_merge_again() {
    let mut ledger = merged_then_undone();
    record(&mut ledger, made(12, Kind::Revert, 11)).unwrap();
    assert_eq!(ledger.occurrence(1, 10), Some(Occurrence::Active));
    record(&mut ledger, made(13, Kind::Revert, 12)).unwrap();
    assert_eq!(
        ledger.occurrence(1, 10),
        Some(Occurrence::Undone { undo_commit: 13 })
    );
    // Reverting that undo restores it once more.
    record(&mut ledger, made(14, Kind::Revert, 13)).unwrap();
    assert_eq!(ledger.occurrence(1, 10), Some(Occurrence::Active));
    // A pick is no merge, and its revert undoes nothing.
    record(&mut ledger, made(15, Kind::CherryPick, 70)).unwrap();
    record(&mut ledger, made(16, Kind::Revert, 15)).unwrap();
    assert_eq!(ledger.occurrence(1, 15), None);
    assert!(ledger.undone_merges(1).is_empty());
}

#[test]
fn a_landed_review_records_its_merge_and_its_retry_is_already_folded() {
    let mut ledger = CustodyLedger::default();
    let review = HomeReviewId::from_ordinal(record(&mut ledger, opened(0, 1)).unwrap());
    let begun = CustodyRecord::SettlementBegun {
        review,
        revision: 0,
        key: [5; 32],
        expected_revision: 4,
        approver: principal(),
    };
    record(&mut ledger, begun).unwrap();
    let audit = super::vocabulary::HomeBranchAudit {
        principal: principal(),
        operation: "approve_merge".to_owned(),
        branch: "main".to_owned(),
        revision: Some(5),
        refusal: None,
    };
    let wrong_revision = CustodyRecord::SettlementLanded {
        review,
        revision: 5,
        commit: 50,
        audit: super::vocabulary::HomeBranchAudit {
            revision: Some(4),
            ..audit.clone()
        },
    };
    assert!(matches!(
        ledger.check(&wrong_revision),
        Err(Denial::Malformed)
    ));
    assert!(ledger.audit().is_empty());
    let landed = CustodyRecord::SettlementLanded {
        review,
        revision: 5,
        commit: 50,
        audit: audit.clone(),
    };
    assert!(!ledger.holds(&landed));
    record(&mut ledger, landed.clone()).unwrap();
    // One record: the landing, what made its commit, and who approved it.
    assert_eq!(ledger.audit(), [audit.clone()]);
    let merge = ledger
        .provenance(1, 50)
        .expect("the landing names its commit");
    assert_eq!(
        (merge.kind, merge.origin, merge.revision),
        (Kind::Merge, 60, 5)
    );
    assert_eq!(ledger.occurrence(1, 50), Some(Occurrence::Active));
    // A retry after an unresolved write is the same landing, already folded.
    assert!(ledger.holds(&landed));
    assert!(!ledger.holds(&wrong_revision));
    let other = CustodyRecord::SettlementLanded {
        review,
        revision: 5,
        commit: 51,
        audit: audit.clone(),
    };
    assert!(!ledger.holds(&other));
    assert!(matches!(ledger.check(&other), Err(Denial::Malformed)));
}

#[test]
fn a_promotion_records_its_merge_with_its_landing_and_a_release_keeps_the_key() {
    let mut ledger = CustodyLedger::default();
    let intent = HomePromotionIntent {
        fork: 3,
        fork_branch: 8,
        fork_revision: 2,
        fork_commit: 80,
        target_branch: 1,
        expected_revision: 4,
        options: [0; 32],
        principal: principal(),
    };
    let promotion = record(&mut ledger, CustodyRecord::PromotionAllocated(intent)).unwrap();
    let key = ledger.promotion_at(promotion).unwrap();
    record(
        &mut ledger,
        CustodyRecord::PromotionBegun {
            promotion,
            promoter: principal(),
        },
    )
    .unwrap();
    record(&mut ledger, CustodyRecord::PromotionReleased { promotion }).unwrap();
    assert_eq!(
        ledger.promotion(key).unwrap().fate,
        HomePromotionFate::Allocated
    );
    record(
        &mut ledger,
        CustodyRecord::PromotionBegun {
            promotion,
            promoter: principal(),
        },
    )
    .unwrap();
    // History read the merge before the promotion's record named it.
    record(&mut ledger, made(5, Kind::Merge, 80)).unwrap();
    let landed = CustodyRecord::PromotionLanded {
        promotion,
        revision: 5,
        commit: 5,
    };
    record(&mut ledger, landed.clone()).unwrap();
    assert_eq!(ledger.provenance(1, 5).unwrap().kind, Kind::Promote);
    // A recovery audits the import under who began it, not who allocated the key.
    assert_eq!(ledger.promotion(key).unwrap().promoter, Some(principal()));
    assert!(ledger.holds(&landed));
    record(&mut ledger, made(6, Kind::Revert, 5)).unwrap();
    assert_eq!(
        ledger.occurrence(1, 5),
        Some(Occurrence::Undone { undo_commit: 6 })
    );
}

#[test]
fn history_read_after_a_reapplication_keeps_its_name() {
    let mut ledger = merged_then_undone();
    record(&mut ledger, made(12, Kind::Reapply, 11)).unwrap();
    // History reads the reapplication as a revert of the undo: already held.
    let read = made(12, Kind::Revert, 11);
    assert!(ledger.holds(&read));
    assert_eq!(ledger.provenance(1, 12).unwrap().kind, Kind::Reapply);
    assert_eq!(
        ledger.occurrence(1, 10),
        Some(Occurrence::Reapplied { reapply_commit: 12 })
    );
}
