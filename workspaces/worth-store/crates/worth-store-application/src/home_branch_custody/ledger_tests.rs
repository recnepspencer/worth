//! The custody fold: what it records, refuses, and reads back from frames.
use super::ledger::CustodyLedger;
use super::record::{digest, encode, CustodyRecord};
use super::record_decode::decode;
use super::vocabulary::*;
use super::HomeBranchCustodyDenial as Denial;
use worth_foundational::facade::HomeIdentity;

pub(super) fn home() -> HomeIdentity {
    HomeIdentity::from_observed_bytes([7; 16]).expect("a nonzero identity")
}

pub(super) fn principal() -> HomeCustodyPrincipal {
    HomeCustodyPrincipal::new("issuer".to_owned(), "agent".to_owned())
}

pub(super) fn opened(conflicts: u32, request_key: u8) -> CustodyRecord {
    CustodyRecord::ReviewOpened {
        opening: opening(conflicts, request_key),
        frontier_pin: worth_runtime_world::facade::PinId::from_retention_owner(u64::from(
            request_key,
        )),
    }
}

pub(super) fn opening(conflicts: u32, request_key: u8) -> HomeReviewOpening {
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
pub(super) fn record(ledger: &mut CustodyLedger, record: CustodyRecord) -> Result<u64, Denial> {
    let position = ledger.position() + 1;
    ledger.check(&record)?;
    let frame = encode(
        home(),
        position,
        ledger.audit_count() as u64 + u64::from(record.audit().is_some()),
        &record,
    );
    let (_, decoded) = decode(home(), position, &frame).expect("its own frame decodes");
    assert_eq!(decoded, record, "a frame reads back as written");
    ledger.apply(position, digest(&frame), decoded)?;
    Ok(position)
}

#[test]
fn a_stale_review_revision_is_refused_and_the_first_transition_stands() {
    let mut ledger = CustodyLedger::default();
    let review = HomeReviewId(record(&mut ledger, opened(2, 1)).unwrap());
    let resolve = |revision, choice| CustodyRecord::ReviewResolved {
        review,
        revision,
        conflict: 0,
        choice: super::HomeReviewChoice::new(&[choice]).unwrap(),
        author: principal(),
    };
    // Two resumers saw revision 0. The first records; the second is refused.
    record(&mut ledger, resolve(0, 1)).unwrap();
    let refused = record(&mut ledger, resolve(0, 0));
    assert!(matches!(
        refused,
        Err(Denial::ReviewRevisionMoved { current: 1 })
    ));
    assert_eq!(
        ledger
            .review(review)
            .unwrap()
            .resolutions
            .get(&0)
            .map(super::HomeReviewChoice::bytes),
        Some(&[1][..])
    );
    // Sealing with a conflict unresolved refuses; once both are, it fixes the draft.
    let seal = |revision| CustodyRecord::ReviewSealed {
        review,
        revision,
        digest: [3; 32],
        author: principal(),
    };
    assert!(matches!(
        record(&mut ledger, seal(1)),
        Err(Denial::ConflictsRemain)
    ));
    let second = CustodyRecord::ReviewResolved {
        review,
        revision: 1,
        conflict: 1,
        choice: super::HomeReviewChoice::new(&[0]).unwrap(),
        author: HomeCustodyPrincipal::new("issuer".to_owned(), "resolver".to_owned()),
    };
    record(&mut ledger, second).unwrap();
    record(&mut ledger, seal(2)).unwrap();
    let sealed = ledger.review(review).unwrap();
    assert_eq!(
        (sealed.phase, sealed.digest),
        (HomeReviewPhase::Sealed, Some([3; 32]))
    );
    // Its authors are its proposer and whoever resolved or sealed it.
    let resolver = HomeCustodyPrincipal::new("issuer".to_owned(), "resolver".to_owned());
    assert_eq!(
        sealed.authors,
        std::collections::BTreeSet::from([principal(), resolver])
    );
    // A sealed draft takes no further resolution.
    let late = CustodyRecord::ReviewResolved {
        review,
        revision: 3,
        conflict: 0,
        choice: super::HomeReviewChoice::new(&[0]).unwrap(),
        author: principal(),
    };
    assert!(matches!(
        record(&mut ledger, late),
        Err(Denial::ReviewPhase(HomeReviewPhase::Sealed))
    ));
}

#[test]
fn a_cancelled_proposal_cannot_begin_settling() {
    let mut ledger = CustodyLedger::default();
    let review = HomeReviewId(record(&mut ledger, opened(0, 2)).unwrap());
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
    let again = opened(0, 2);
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
            0,
            &CustodyRecord::PromotionAllocated(intent)
        ))
    );
    record(
        &mut ledger,
        CustodyRecord::PromotionBegun {
            promotion,
            promoter: principal(),
        },
    )
    .unwrap();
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
fn a_frame_of_another_home_or_position_is_refused() {
    let audit = CustodyRecord::Audit(HomeBranchAudit {
        principal: principal(),
        operation: "merge".to_owned(),
        branch: "main".to_owned(),
        revision: None,
        refusal: Some("query.host.branch.moved".to_owned()),
    });
    let frame = encode(home(), 1, 1, &audit);
    let other = HomeIdentity::from_observed_bytes([8; 16]).unwrap();
    assert!(matches!(decode(other, 1, &frame), Err(Denial::Malformed)));
    assert!(matches!(decode(home(), 2, &frame), Err(Denial::Malformed)));
    let mut torn = frame.clone();
    torn.pop();
    assert!(matches!(decode(home(), 1, &torn), Err(Denial::Malformed)));
}

#[test]
fn a_review_holds_its_own_frontier_until_it_is_cancelled() {
    let mut ledger = CustodyLedger::default();
    let review = HomeReviewId(record(&mut ledger, opened(2, 1)).unwrap());
    let pin = ledger.review(review).unwrap().frontier_pin;
    assert!(ledger.active_frontier_pins().contains(&pin));
    let shared = CustodyRecord::ReviewOpened {
        opening: opening(2, 2),
        frontier_pin: pin,
    };
    assert!(matches!(
        record(&mut ledger, shared),
        Err(Denial::Malformed)
    ));

    let cancelled = CustodyRecord::ReviewCancelled {
        review,
        revision: 0,
    };
    record(&mut ledger, cancelled.clone()).unwrap();
    assert!(ledger.holds(&cancelled), "a lost reply replays");
    assert!(ledger.active_frontier_pins().is_empty());
}

#[test]
fn a_materialized_review_keeps_both_frontiers_and_records_only_its_candidate_landing() {
    use worth_runtime_world::facade::PinId;

    let mut ledger = CustodyLedger::default();
    let review = HomeReviewId(record(&mut ledger, opened(0, 1)).unwrap());
    let pin = PinId::from_retention_owner(2);
    let materialized = CustodyRecord::ReviewMaterialized {
        review,
        revision: 0,
        candidate: HomeReviewCandidate {
            review_branch: 3,
            review_branch_head: 70,
            branch_revision: 6,
            frontier_pin: pin,
        },
        digest: [7; 32],
    };
    record(&mut ledger, materialized.clone()).unwrap();
    let entry = ledger.review(review).unwrap();
    assert_eq!(entry.digest, Some([7; 32]));
    assert_eq!(
        ledger.active_frontier_pins(),
        [entry.frontier_pin, pin].into()
    );
    assert!(matches!(
        record(&mut ledger, materialized),
        Err(Denial::ReviewRevisionMoved { current: 1 })
    ));
    record(
        &mut ledger,
        CustodyRecord::SettlementBegun {
            review,
            revision: 1,
            key: [9; 32],
            expected_revision: 4,
            approver: principal(),
        },
    )
    .unwrap();
    let landed = |commit| CustodyRecord::SettlementLanded {
        review,
        revision: 5,
        commit,
        audit: HomeBranchAudit {
            principal: principal(),
            operation: "approve_merge".to_owned(),
            branch: "main".to_owned(),
            revision: Some(5),
            refusal: None,
        },
    };
    assert!(matches!(
        record(&mut ledger, landed(71)),
        Err(Denial::Malformed)
    ));
    record(&mut ledger, landed(70)).unwrap();
    assert!(ledger.active_frontier_pins().is_empty());
}
