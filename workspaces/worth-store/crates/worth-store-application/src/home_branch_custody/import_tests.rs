//! An imported review, its archive and its audit are one custody frame.
use super::import_vocabulary::HomeReviewImport;
use super::ledger::CustodyLedger;
use super::ledger_tests::{home, opening, record};
use super::record::{encode, CustodyRecord};
use super::record_decode::decode;
use super::vocabulary::*;
use super::HomeBranchCustodyDenial as Denial;
use worth_runtime_world::facade::PinId;

fn import(resolutions: Vec<(u32, u8)>) -> HomeReviewImport {
    HomeReviewImport {
        archive: [3; 32],
        root: [4; 32],
        commits: vec![59, 61],
        digest: [9; 32],
        resolutions: resolutions
            .into_iter()
            .map(|(index, side)| (index, super::HomeReviewChoice::new(&[side]).unwrap()))
            .collect(),
    }
}

fn audit(opening: &HomeReviewOpening) -> HomeBranchAudit {
    HomeBranchAudit {
        principal: opening.proposer.clone(),
        operation: "import_review_archive".to_owned(),
        branch: "primary".to_owned(),
        revision: Some(opening.target_revision),
        refusal: None,
    }
}

fn imported(opening: HomeReviewOpening, import: HomeReviewImport) -> CustodyRecord {
    let audit = audit(&opening);
    CustodyRecord::ReviewImported {
        opening,
        frontier_pin: PinId::from_retention_owner(7),
        import,
        audit,
    }
}

#[test]
fn an_imported_review_is_proposed_with_its_sides_and_audited_in_one_frame() {
    let mut ledger = CustodyLedger::default();
    let opening = opening(2, 3);
    let sides = vec![(0, 1), (1, 0)];
    let written = imported(opening.clone(), import(sides.clone()));
    let frame = encode(home(), 1, 1, &written);
    for end in 0..frame.len() {
        assert!(matches!(
            decode(home(), 1, &frame[..end]),
            Err(Denial::Malformed)
        ));
    }
    assert!(ledger.requested(&opening.request_key).is_none());
    assert!(ledger.audit().is_empty() && ledger.imports().is_empty());
    let review = HomeReviewId(record(&mut ledger, written).unwrap());
    let entry = ledger.review(review).unwrap();
    assert_eq!(entry.phase, HomeReviewPhase::Proposed);
    assert_eq!(entry.digest, Some([9; 32]));
    assert!(entry
        .resolutions
        .iter()
        .map(|(i, s)| (*i, s.bytes()[0]))
        .eq(sides));
    assert_eq!(ledger.audit(), &[audit(&opening)]);
    let [held] = ledger.imports() else {
        panic!("one import")
    };
    assert_eq!((held.review, held.import.root), (review, [4; 32]));
    let mut again = imported(opening, import(vec![(0, 1), (1, 0)]));
    if let CustodyRecord::ReviewImported { frontier_pin, .. } = &mut again {
        *frontier_pin = PinId::from_retention_owner(8);
    }
    let again = record(&mut ledger, again);
    assert!(matches!(again, Err(Denial::RequestKeyInUse)));
    assert_eq!(ledger.audit().len(), 1, "a refused import audits nothing");
}

#[test]
fn an_import_without_its_own_audit_or_sides_is_never_written() {
    let refused = |written: CustodyRecord| {
        let mut ledger = CustodyLedger::default();
        assert!(matches!(
            record(&mut ledger, written),
            Err(Denial::Malformed)
        ));
        assert!(ledger.audit().is_empty() && ledger.imports().is_empty());
    };
    let with = |edit: &dyn Fn(&mut HomeBranchAudit)| {
        let opening = opening(0, 3);
        let mut edited = audit(&opening);
        edit(&mut edited);
        CustodyRecord::ReviewImported {
            opening,
            frontier_pin: PinId::from_retention_owner(7),
            import: import(Vec::new()),
            audit: edited,
        }
    };
    refused(with(&|audit| {
        audit.principal = HomeCustodyPrincipal::new("issuer".to_owned(), "other".to_owned());
    }));
    refused(with(&|audit| audit.revision = None));
    refused(with(&|audit| audit.refusal = Some("refused".to_owned())));
    refused(with(&|audit| audit.branch.clear()));
    refused(imported(opening(1, 3), import(Vec::new())));
    refused(imported(opening(2, 3), import(vec![(1, 0), (0, 1)])));
    refused(imported(
        opening(0, 3),
        HomeReviewImport {
            digest: [8; 32],
            ..import(Vec::new())
        },
    ));
}
