use worth_relational::facade::runtime::{InvariantDecisionKind, InvariantExecutionPoint};

use super::{ReceiptFact, RequirementFact, UnrequestedReceipts};

const REQUIRED: (&str, u16, u16, InvariantExecutionPoint) =
    ("required", 1, 0, InvariantExecutionPoint::CommitBoundary);
const EXTRA: (&str, u16, u16, InvariantExecutionPoint) =
    ("unused", 1, 0, InvariantExecutionPoint::CommitBoundary);

fn receipt(
    key: (&'static str, u16, u16, InvariantExecutionPoint),
    decision: InvariantDecisionKind,
) -> ReceiptFact<'static> {
    ReceiptFact {
        key,
        decision,
        bound: true,
        work: 1,
    }
}

fn close(
    receipts: &[ReceiptFact<'_>],
    requirements: &[RequirementFact<'_>],
    work: u64,
) -> Result<u64, crate::domain_computation::WorthQueryInvariantExecutionFailure> {
    super::close(
        receipts,
        requirements,
        work,
        UnrequestedReceipts::Inapplicable,
    )
}

fn settle(
    receipts: &[ReceiptFact<'_>],
    requirements: &[RequirementFact<'_>],
    work: u64,
) -> Result<u64, crate::domain_computation::WorthQueryInvariantExecutionFailure> {
    super::close(
        receipts,
        requirements,
        work,
        UnrequestedReceipts::SettlementOwned,
    )
}

fn required() -> RequirementFact<'static> {
    RequirementFact {
        key: REQUIRED,
        maximum_work: Some(2),
    }
}

#[test]
fn required_non_applicability_and_unrequested_non_applicability_close() {
    let receipts = [
        receipt(REQUIRED, InvariantDecisionKind::NotApplicable),
        receipt(EXTRA, InvariantDecisionKind::NotApplicable),
    ];
    assert!(close(&receipts, &[required()], 3).is_ok());
}

#[test]
fn unrequested_execution_and_failed_required_decisions_deny() {
    let receipts = [
        receipt(REQUIRED, InvariantDecisionKind::Passed),
        receipt(EXTRA, InvariantDecisionKind::Passed),
    ];
    assert!(close(&receipts, &[required()], 0).is_err());
    for decision in [
        InvariantDecisionKind::Violated,
        InvariantDecisionKind::Advisory,
    ] {
        assert!(close(&[receipt(REQUIRED, decision)], &[required()], 0).is_err());
    }
}

#[test]
fn ordering_candidate_binding_and_work_are_required() {
    let passed = receipt(REQUIRED, InvariantDecisionKind::Passed);
    assert!(close(&[passed, passed], &[required()], 0).is_err());
    assert!(close(
        &[receipt(EXTRA, InvariantDecisionKind::NotApplicable), passed],
        &[required()],
        0
    )
    .is_err());
    assert!(close(
        &[ReceiptFact {
            bound: false,
            ..passed
        }],
        &[required()],
        0
    )
    .is_err());
    assert!(close(
        &[
            passed,
            ReceiptFact {
                bound: false,
                ..receipt(EXTRA, InvariantDecisionKind::NotApplicable)
            }
        ],
        &[required()],
        0
    )
    .is_err());
    assert!(close(&[ReceiptFact { work: 3, ..passed }], &[required()], 0).is_err());
}

#[test]
fn absent_work_ceiling_preserves_receipt_authority_without_refusing_large_work() {
    let passed = ReceiptFact {
        work: 8_193,
        ..receipt(REQUIRED, InvariantDecisionKind::Passed)
    };
    let unlimited = RequirementFact {
        maximum_work: None,
        ..required()
    };
    assert_eq!(close(&[passed], &[unlimited], 0).unwrap(), 8_193);
    assert!(close(
        &[ReceiptFact {
            bound: false,
            ..passed
        }],
        &[unlimited],
        0
    )
    .is_err());
    assert!(close(&[passed], &[required()], 0).is_err());
}

#[test]
fn platform_custody_receipt_uses_no_intrinsic_work_ceiling() {
    let (id, major, minor, maximum_work) =
        crate::domain_computation::primary_graph::workflow::schema::fact_custody_receipt_contract();
    assert_eq!(maximum_work, None);
    let key = (id, major, minor, InvariantExecutionPoint::CommitBoundary);
    let passed = ReceiptFact {
        work: 2_000_001,
        ..receipt(key, InvariantDecisionKind::Passed)
    };
    let required = RequirementFact { key, maximum_work };
    assert_eq!(close(&[passed], &[required], 0).unwrap(), 2_000_001);
    assert!(close(
        &[ReceiptFact {
            bound: false,
            ..passed
        }],
        &[required],
        0
    )
    .is_err());
}

#[test]
fn shared_group_invocation_counts_once_and_satisfies_every_actor_bound() {
    let passed = ReceiptFact {
        work: 2,
        ..receipt(REQUIRED, InvariantDecisionKind::Passed)
    };
    assert_eq!(close(&[passed], &[required(), required()], 3).unwrap(), 5);
    let tighter = RequirementFact {
        maximum_work: Some(1),
        ..required()
    };
    for requirements in [[required(), tighter], [tighter, required()]] {
        assert!(close(&[passed], &requirements, 0).is_err());
    }
}

#[test]
fn a_settlement_owns_a_passed_rule_no_member_requires() {
    // A merge body ran a rule no producer lists. An authored root never
    // declared it and refuses; the settlement owns it and pays its work.
    let receipts = [
        receipt(REQUIRED, InvariantDecisionKind::Passed),
        receipt(EXTRA, InvariantDecisionKind::Passed),
    ];
    assert!(close(&receipts, &[required()], 0).is_err());
    assert_eq!(settle(&receipts, &[required()], 0).unwrap(), 2);
    // Owning a rule never admits a failed or unbound one, nor a missing
    // member requirement.
    for decision in [
        InvariantDecisionKind::Violated,
        InvariantDecisionKind::Advisory,
    ] {
        let receipts = [
            receipt(REQUIRED, InvariantDecisionKind::Passed),
            receipt(EXTRA, decision),
        ];
        assert!(settle(&receipts, &[required()], 0).is_err());
    }
    let unbound = ReceiptFact {
        bound: false,
        ..receipt(EXTRA, InvariantDecisionKind::Passed)
    };
    let receipts = [receipt(REQUIRED, InvariantDecisionKind::Passed), unbound];
    assert!(settle(&receipts, &[required()], 0).is_err());
    let receipts = [receipt(EXTRA, InvariantDecisionKind::Passed)];
    assert!(settle(&receipts, &[required()], 0).is_err());
}
