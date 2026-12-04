use crate::domain_computation::primary_graph::PrimaryGraphHandleWorkflowExt;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_foundational::facade::{AspectFieldLocator, AspectValue, InternedString};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

use worth_relational::facade::identity::EntityId;

use super::super::PublishedWorkflowInstanceRef;
use super::super::WorthQueryApplicationUncommitted;

pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_proposal_program::PreparedWorkflowProposal;

pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_proposal_program::publication::reference;
pub use reference::PublishedWorkflowProposalRef;
pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::workflow_proposal_program::publication::read_only;
/// A workflow proposal that landed: the proposal, the transition it opened, its commit
/// receipt from this actual publication.
#[derive(Debug)]
pub struct PerformedWorkflowProposal {
    proposal: PublishedWorkflowProposalRef,
    transition: EntityId,
    receipt: super::super::WorthQueryApplicationCommitReceipt,
}

impl PerformedWorkflowProposal {
    pub const fn proposal(&self) -> &PublishedWorkflowProposalRef {
        &self.proposal
    }
    pub const fn transition(&self) -> EntityId {
        self.transition
    }
    pub fn node_path(&self) -> &str {
        self.proposal.node_path()
    }
    pub const fn receipt(&self) -> &super::super::WorthQueryApplicationCommitReceipt {
        &self.receipt
    }
}

/// What executing a workflow proposal produced. `ProjectionDenied` means the commit landed
/// but its receipt did not record this proposal on the instance's branch.
#[derive(Debug)]
pub enum WorkflowProposalOutcome {
    RecoveredCommitted(crate::domain_computation::primary_graph::provider::WorthQueryRecoveredApplicationCommitReceipt),
    Published(PerformedWorkflowProposal),
    /// The commit did not land. A fresh landed commit is the
    /// performed variant.
    Application(WorthQueryApplicationUncommitted),
    ProjectionDenied(super::super::WorthQueryApplicationCommitReceipt),
}

struct ProjectionContext {
    transition_identity_locator: AspectFieldLocator,
    proposal_identity_locator: AspectFieldLocator,
    proposal_node_path_locator: AspectFieldLocator,
    instance: PublishedWorkflowInstanceRef,
    operation: String,
    input_type: String,
    input_identity: [u8; 32],
    source_identity: Option<[u8; 32]>,
}

fn project(
    receipt: super::super::WorthQueryApplicationCommitReceipt,
    context: ProjectionContext,
) -> WorkflowProposalOutcome {
    if receipt.product_branch() != context.instance.branch() {
        return WorkflowProposalOutcome::ProjectionDenied(receipt);
    }
    let transition = unique_created_text(&receipt, &context.transition_identity_locator);
    let proposal = unique_created_text_pair(
        &receipt,
        &context.proposal_identity_locator,
        &context.proposal_node_path_locator,
    );
    let (Some((transition, _)), Some((proposal, identity, node_path))) = (transition, proposal)
    else {
        return WorkflowProposalOutcome::ProjectionDenied(receipt);
    };
    let Some(published) = PublishedWorkflowProposalRef::from_committed_proposal(
        &receipt,
        &context.instance,
        proposal,
        identity.into(),
        context.operation.into(),
        context.input_type.into(),
        context.input_identity,
        context.source_identity,
        node_path.into(),
    ) else {
        return WorkflowProposalOutcome::ProjectionDenied(receipt);
    };
    WorkflowProposalOutcome::Published(PerformedWorkflowProposal {
        proposal: published,
        transition,
        receipt,
    })
}

fn unique_created_text(
    receipt: &super::super::WorthQueryApplicationCommitReceipt,
    locator: &AspectFieldLocator,
) -> Option<(EntityId, String)> {
    let candidates = receipt
        .committed_changes()
        .entity_changes()
        .filter(|(_, change)| {
            *change == worth_relational::facade::publication::RecordStructuralChange::Created
        })
        .filter_map(|(entity, _)| {
            receipt
                .committed_changes()
                .committed_field_values(entity, &[locator])
                .and_then(|values| match values.as_slice() {
                    [AspectValue::String(InternedString::Stored(value))] => {
                        let value = value.as_string();
                        {
                            Some((entity, value.clone()))
                        }
                    }
                    [AspectValue::String(InternedString::Raw(value))] => {
                        Some((entity, value.clone()))
                    }
                    _ => None,
                })
        })
        .collect::<Vec<_>>();
    let [candidate] = candidates.as_slice() else {
        return None;
    };
    Some(candidate.clone())
}

fn unique_created_text_pair(
    receipt: &super::super::WorthQueryApplicationCommitReceipt,
    first: &AspectFieldLocator,
    second: &AspectFieldLocator,
) -> Option<(EntityId, String, String)> {
    let candidates = receipt
        .committed_changes()
        .entity_changes()
        .filter(|(_, change)| {
            *change == worth_relational::facade::publication::RecordStructuralChange::Created
        })
        .filter_map(|(entity, _)| {
            receipt
                .committed_changes()
                .committed_field_values(entity, &[first, second])
                .and_then(|values| match values.as_slice() {
                    [a, b] => Some((entity, a.raw_text()?.to_owned(), b.raw_text()?.to_owned())),
                    _ => None,
                })
        })
        .collect::<Vec<_>>();
    let [candidate] = candidates.as_slice() else {
        return None;
    };
    Some(candidate.clone())
}

mod coordination;
