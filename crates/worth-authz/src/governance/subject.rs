//! Inputs shared by merge and action quorum decisions.

use worth_id::{BranchId, EntityId};

use super::{AuthorSet, MergeRequest, QuorumExpr, RuleId};
use crate::{Audience, FactReader, RowRef};

/// One action on a stored subject. Author separation is decided by each clause.
pub struct ActionApprovalRequest<'a> {
    actor: Audience,
    subject: RowRef,
    approvers: &'a [EntityId],
    authors: &'a AuthorSet,
    rules: &'a [(RuleId, QuorumExpr)],
}

impl<'a> ActionApprovalRequest<'a> {
    pub fn new(
        actor: Audience,
        subject: RowRef,
        approvers: &'a [EntityId],
        authors: &'a AuthorSet,
        rules: &'a [(RuleId, QuorumExpr)],
    ) -> Self {
        Self {
            actor,
            subject,
            approvers,
            authors,
            rules,
        }
    }
}

/// The evidence the quorum engine reads. Only a merge also requires
/// source access and separates the lander from the approvers.
pub struct ApprovalSubject<'a> {
    pub(super) actor: Audience,
    pub(super) source: Option<(BranchId, Option<&'a dyn FactReader>)>,
    pub(super) touched: &'a [RowRef],
    pub(super) approvers: &'a [EntityId],
    pub(super) authors: Option<&'a AuthorSet>,
    pub(super) quorum: &'a [(RuleId, QuorumExpr)],
}

impl<'a> From<&'a MergeRequest<'_>> for ApprovalSubject<'a> {
    fn from(request: &'a MergeRequest<'_>) -> Self {
        Self {
            actor: request.actor,
            source: Some((request.source, request.source_facts)),
            touched: request.touched,
            approvers: request.approvers,
            authors: request.authors,
            quorum: request.quorum,
        }
    }
}

impl<'a> From<&'a ActionApprovalRequest<'_>> for ApprovalSubject<'a> {
    fn from(request: &'a ActionApprovalRequest<'_>) -> Self {
        Self {
            actor: request.actor,
            source: None,
            touched: std::slice::from_ref(&request.subject),
            approvers: request.approvers,
            authors: Some(request.authors),
            quorum: request.rules,
        }
    }
}
