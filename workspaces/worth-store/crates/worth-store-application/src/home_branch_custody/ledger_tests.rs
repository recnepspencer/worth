//! The custody fold: what it records, refuses, and reads back from frames.
use super::ledger::{CustodyLedger, HomeMergeOccurrence};
use super::record::{digest, encode, CustodyRecord};
use super::record_decode::decode;
use super::vocabulary::*;
use super::HomeBranchCustodyDenial as Denial;
use worth_foundational::facade::HomeIdentity;

fn home() -> HomeIdentity {
    HomeIdentity::from_observed_bytes([7; 16]).expect("a nonzero identity")
}

fn principal() -> HomeCustodyPrincipal {
    HomeCustodyPrincipal::new("issuer".to_owned(), "agent".to_owned())
}

fn opening(conflicts: u32, request_key: u8) -> HomeReviewOpening {
    HomeReviewOpening {
        target_branch: 1,
        target_revision: 4,
        target_commit: 40,
        source_branch: 2,
        source_revision: 6,
        source_commit: 60,
        conflicts,
        proposer: principal(),
        request_key: [request_key; 32],
        sealed: (conflicts == 0).then_some([9; 32]),
    }
}

/// Encodes, decodes and folds `record` at the ledger's next position, as a
/// Directory Home writes and readmits it.
fn record(ledger: &mut CustodyLedger, record: CustodyRecord) -> Result<u64, Denial> {
    let position = ledger.position() + 1;
    ledger.check(&record)?;
    let frame = encode(home(), position, &record);
    let decoded = decode(home(), position, &frame).expect("its own frame decodes");
    assert_eq!(decoded, record, "a frame reads back as written");
    ledger.apply(position, digest(&frame), decoded)?;
    Ok(position)
}

#[test]
fn a_stale_review_revision_is_refused_and_the_first_transition_stands() {
    let mut ledger = CustodyLedger::default();
    let review =
        HomeReviewId(record(&mut ledger, CustodyRecord::ReviewOpened(opening(2, 1))).unwrap());
    let resolve = |revision, choice| CustodyRecord::ReviewResolved {
        review,
        revision,
        conflict: 0,
        choice,
    };
    // Two resumers saw revision 0. The first records; the second is refused.
    record(&mut ledger, resolve(0, 1)).unwrap();
    let refused = record(&mut ledger, resolve(0, 0));
    assert!(matches!(
        refused,
        Err(Denial::ReviewRevisionMoved { current: 1 })
    ));
    assert_eq!(ledger.review(review).unwrap().resolutions.get(&0), Some(&1));
    // Sealing with a conflict unresolved refuses; once both are, it fixes the draft.
    let seal = |revision| CustodyRecord::ReviewSealed {
        review,
        revision,
        digest: [3; 32],
    };
    assert!(matches!(
        record(&mut ledger, seal(1)),
        Err(Denial::ConflictsRemain)
    ));
    let second = CustodyRecord::ReviewResolved {
        review,
        revision: 1,
        conflict: 1,
        choice: 0,
    };
    record(&mut ledger, second).unwrap();
    record(&mut ledger, seal(2)).unwrap();
    let sealed = ledger.review(review).unwrap();
    assert_eq!(
        (sealed.phase, sealed.digest),
        (HomeReviewPhase::Sealed, Some([3; 32]))
    );
    // A sealed draft takes no further resolution.
    let late = CustodyRecord::ReviewResolved {
        review,
        revision: 3,
        conflict: 0,
        choice: 0,
    };
    assert!(matches!(
        record(&mut ledger, late),
        Err(Denial::ReviewPhase(HomeReviewPhase::Sealed))
    ));
}

#[test]
fn a_cancelled_proposal_cannot_begin_settling() {
    let mut ledger = CustodyLedger::default();
    let review =
        HomeReviewId(record(&mut ledger, CustodyRecord::ReviewOpened(opening(0, 2))).unwrap());
    assert_eq!(
        ledger.review(review).unwrap().phase,
        HomeReviewPhase::Proposed
    );
    record(
        &mut ledger,
        CustodyRecord::ReviewCancelled {
            review,
            revision: 0,
        },
    )
    .unwrap();
    let begun = CustodyRecord::SettlementBegun {
        review,
        revision: 0,
        key: [5; 32],
        expected_revision: 4,
        approver: principal(),
    };
    assert!(matches!(
        record(&mut ledger, begun),
        Err(Denial::ReviewRevisionMoved { current: 1 })
    ));
    // The same request key opens nothing new.
    let again = CustodyRecord::ReviewOpened(opening(0, 2));
    assert!(matches!(
        record(&mut ledger, again),
        Err(Denial::RequestKeyInUse)
    ));
}

#[test]
fn a_promotion_key_is_its_allocation_frame_and_settles_at_most_once() {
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
    let promotion = record(
        &mut ledger,
        CustodyRecord::PromotionAllocated(intent.clone()),
    )
    .unwrap();
    let key = ledger.promotion_at(promotion).unwrap();
    assert_eq!(
        key.0,
        digest(&encode(
            home(),
            promotion,
            &CustodyRecord::PromotionAllocated(intent)
        ))
    );
    record(&mut ledger, CustodyRecord::PromotionBegun { promotion }).unwrap();
    let landed = CustodyRecord::PromotionLanded {
        promotion,
        revision: 5,
        commit: 90,
    };
    record(&mut ledger, landed.clone()).unwrap();
    assert!(matches!(
        record(&mut ledger, landed),
        Err(Denial::PromotionSettled)
    ));
    let voided = CustodyRecord::PromotionVoided { promotion };
    assert!(matches!(
        record(&mut ledger, voided),
        Err(Denial::PromotionSettled)
    ));
    let fate = ledger.promotion(key).unwrap().fate;
    assert_eq!(
        fate,
        HomePromotionFate::Settled {
            revision: 5,
            commit: 90
        }
    );
}

#[test]
fn reverting_a_merge_undoes_it_and_reverting_the_undo_or_reapplying_restores_it() {
    let mut ledger = CustodyLedger::default();
    let made = |commit, kind, origin| {
        CustodyRecord::Provenance(HomeCommitProvenance {
            branch: 1,
            revision: commit,
            commit,
            kind,
            origin,
        })
    };
    use HomeCommitProvenanceKind as Kind;
    record(&mut ledger, made(10, Kind::Merge, 60)).unwrap();
    assert_eq!(ledger.occurrence(1, 10), Some(HomeMergeOccurrence::Active));
    record(&mut ledger, made(11, Kind::Revert, 10)).unwrap();
    assert_eq!(
        ledger.occurrence(1, 10),
        Some(HomeMergeOccurrence::Undone { undo_commit: 11 })
    );
    assert_eq!(ledger.undone_merges(1).len(), 1);
    // Reverting the undo restores the merge.
    record(&mut ledger, made(12, Kind::Revert, 11)).unwrap();
    assert_eq!(ledger.occurrence(1, 10), Some(HomeMergeOccurrence::Active));
    // Undone again, then reapplied under new identities.
    record(&mut ledger, made(13, Kind::Revert, 10)).unwrap();
    record(&mut ledger, made(14, Kind::Reapply, 13)).unwrap();
    assert_eq!(
        ledger.occurrence(1, 10),
        Some(HomeMergeOccurrence::Reapplied { reapply_commit: 14 })
    );
    assert!(ledger.undone_merges(1).is_empty());
    // A pick is no merge, and its revert undoes nothing.
    record(&mut ledger, made(15, Kind::CherryPick, 70)).unwrap();
    record(&mut ledger, made(16, Kind::Revert, 15)).unwrap();
    assert_eq!(ledger.occurrence(1, 15), None);
    assert!(ledger.undone_merges(1).is_empty());
}

#[test]
fn a_frame_of_another_home_or_position_is_refused() {
    let audit = CustodyRecord::Audit(HomeBranchAudit {
        principal: principal(),
        operation: "merge".to_owned(),
        branch: "main".to_owned(),
        revision: None,
        refusal: Some("query.host.branch.moved".to_owned()),
    });
    let frame = encode(home(), 1, &audit);
    let other = HomeIdentity::from_observed_bytes([8; 16]).unwrap();
    assert!(matches!(decode(other, 1, &frame), Err(Denial::Malformed)));
    assert!(matches!(decode(home(), 2, &frame), Err(Denial::Malformed)));
    let mut torn = frame.clone();
    torn.pop();
    assert!(matches!(decode(home(), 1, &torn), Err(Denial::Malformed)));
}
