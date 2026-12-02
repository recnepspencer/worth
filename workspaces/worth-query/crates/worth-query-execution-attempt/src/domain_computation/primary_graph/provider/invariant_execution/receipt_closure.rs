pub mod coupled;
pub use coupled::ClosedCoupledInvariantReceipts;
use worth_query_declaration::facade::application_schema::ApplicationInvariantExecutionPoint;
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationInvariantDescriptor,
    WorthQueryInstalledInvariantExecutionRequirement,
};
use worth_relational::facade::{
    mvcc::{CustomInvariantExecutionReceipt, RelationalMutationInvariantEvidence},
    runtime::{InvariantDecisionKind, InvariantExecutionPoint},
};

use crate::domain_computation::WorthQueryInvariantExecutionFailure;

#[cfg(test)]
mod tests;

type ReceiptKey<'a> = (&'a str, u16, u16, InvariantExecutionPoint);

#[derive(Clone, Copy)]
struct ReceiptFact<'a> {
    key: ReceiptKey<'a>,
    decision: InvariantDecisionKind,
    bound: bool,
    work: u64,
}

#[derive(Clone, Copy)]
struct RequirementFact<'a> {
    key: ReceiptKey<'a>,
    maximum_work: Option<u64>,
}

/// Who answers for a receipt no requirement names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UnrequestedReceipts {
    /// An authored root declares every rule its operation runs: a rule it did
    /// not declare may only have found itself inapplicable.
    Inapplicable,
    /// A settlement is not an operation and declares no rule. Its body meets
    /// every rule the target enforces, so a rule no producer lists that the
    /// body passed (or that does not apply) is the settlement's own, and its
    /// work is charged to the settlement.
    SettlementOwned,
}

impl UnrequestedReceipts {
    fn admits(self, decision: InvariantDecisionKind) -> bool {
        match self {
            Self::Inapplicable => decision == InvariantDecisionKind::NotApplicable,
            Self::SettlementOwned => matches!(
                decision,
                InvariantDecisionKind::Passed | InvariantDecisionKind::NotApplicable
            ),
        }
    }
}

/// Consumes the owner's exact invocation set, including unrequested extra rules.
pub(super) fn validate_receipt_closure(
    evidence: &RelationalMutationInvariantEvidence,
    requirements: &[WorthQueryInstalledInvariantExecutionRequirement],
    semantic_work: u64,
    unrequested: UnrequestedReceipts,
) -> Result<u64, WorthQueryInvariantExecutionFailure> {
    let receipts = evidence
        .custom_invariant_execution_receipts()
        .iter()
        .map(|receipt| receipt_fact(receipt, evidence))
        .collect::<Vec<_>>();
    let mut requirements = requirements
        .iter()
        .filter_map(|requirement| requirement.application_invariant())
        .map(requirement_fact)
        .collect::<Vec<_>>();
    let (rule_id, major, minor, maximum_work) =
        crate::domain_computation::primary_graph::workflow::schema::fact_custody_receipt_contract();
    requirements.push(RequirementFact {
        key: (
            rule_id,
            major,
            minor,
            InvariantExecutionPoint::CommitBoundary,
        ),
        maximum_work,
    });
    close(&receipts, &requirements, semantic_work, unrequested)
}

fn close(
    receipts: &[ReceiptFact<'_>],
    requirements: &[RequirementFact<'_>],
    semantic_work: u64,
    unrequested: UnrequestedReceipts,
) -> Result<u64, WorthQueryInvariantExecutionFailure> {
    let requested = |receipt: &ReceiptFact<'_>| {
        requirements
            .iter()
            .any(|required| required.key == receipt.key)
    };
    if receipts.windows(2).any(|pair| pair[0].key >= pair[1].key)
        || receipts.iter().any(|receipt| {
            !receipt.bound || (!requested(receipt) && !unrequested.admits(receipt.decision))
        })
    {
        return Err(super::closure_failure(
            "Relational custom invariant receipts do not match the installed invocation set",
        ));
    }
    let owned_work = match unrequested {
        UnrequestedReceipts::Inapplicable => semantic_work,
        UnrequestedReceipts::SettlementOwned => receipts
            .iter()
            .filter(|receipt| !requested(receipt))
            .try_fold(semantic_work, |total, receipt| {
                total.checked_add(receipt.work)
            })
            .ok_or_else(super::owner_failure)?,
    };
    let mut counted = std::collections::BTreeSet::new();
    requirements.iter().try_fold(owned_work, |total, required| {
        let index = receipts
            .binary_search_by(|receipt| receipt.key.cmp(&required.key))
            .map_err(|_| super::closure_failure("required custom invariant receipt is absent"))?;
        let work = validate_required_receipt(receipts[index], *required)?;
        let work = if counted.insert(required.key) {
            work
        } else {
            0
        };
        total.checked_add(work).ok_or_else(super::owner_failure)
    })
}

fn validate_required_receipt(
    receipt: ReceiptFact<'_>,
    required: RequirementFact<'_>,
) -> Result<u64, WorthQueryInvariantExecutionFailure> {
    if !receipt.bound
        || !matches!(
            receipt.decision,
            InvariantDecisionKind::Passed | InvariantDecisionKind::NotApplicable
        )
        || required
            .maximum_work
            .is_some_and(|maximum| receipt.work > maximum)
    {
        return Err(super::closure_failure(
            "custom invariant receipt does not prove this candidate within its installed contract",
        ));
    }
    Ok(receipt.work)
}

fn receipt_fact<'a>(
    receipt: &'a CustomInvariantExecutionReceipt,
    evidence: &RelationalMutationInvariantEvidence,
) -> ReceiptFact<'a> {
    ReceiptFact {
        key: receipt_key(receipt),
        decision: receipt.verdict(),
        bound: receipt.provenance().proposal_identity.as_ref()
            == Some(evidence.proposal_identity())
            && receipt.provenance().version_id == evidence.proposed_version(),
        work: receipt.work_units().get(),
    }
}

fn requirement_fact(
    descriptor: &WorthQueryInstalledApplicationInvariantDescriptor,
) -> RequirementFact<'_> {
    RequirementFact {
        key: requirement_key(descriptor),
        maximum_work: descriptor
            .maximum_work_units()
            .map(std::num::NonZeroU64::get),
    }
}

fn receipt_key(receipt: &CustomInvariantExecutionReceipt) -> ReceiptKey<'_> {
    let version = receipt.semantic_version();
    (
        receipt.rule_id().as_str(),
        version.major,
        version.minor,
        receipt.execution_point(),
    )
}

fn requirement_key(
    descriptor: &WorthQueryInstalledApplicationInvariantDescriptor,
) -> ReceiptKey<'_> {
    (
        descriptor.identifier(),
        descriptor.major(),
        descriptor.minor(),
        execution_point(descriptor.execution_point()),
    )
}

fn execution_point(point: ApplicationInvariantExecutionPoint) -> InvariantExecutionPoint {
    match point {
        ApplicationInvariantExecutionPoint::CommitBoundary => {
            InvariantExecutionPoint::CommitBoundary
        }
        ApplicationInvariantExecutionPoint::MutationSensitive => {
            InvariantExecutionPoint::MutationSensitive
        }
        ApplicationInvariantExecutionPoint::SnapshotPublication => {
            InvariantExecutionPoint::SnapshotPublication
        }
    }
}
