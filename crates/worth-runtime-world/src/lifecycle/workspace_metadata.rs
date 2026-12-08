//! Workspace metadata carried by the canonical World movements.
use std::sync::Arc;

pub(crate) const MAXIMUM_WORKSPACE_TEXT_BYTES: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProductNavigationPrincipal {
    issuer: String,
    subject: String,
}

impl ProductNavigationPrincipal {
    pub fn new(issuer: String, subject: String) -> Option<Self> {
        (issuer.len() <= MAXIMUM_WORKSPACE_TEXT_BYTES
            && subject.len() <= MAXIMUM_WORKSPACE_TEXT_BYTES)
            .then_some(Self { issuer, subject })
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        let mut digest = worth_foundational::Sha256Digest::default();
        for part in [self.issuer.as_bytes(), self.subject.as_bytes()] {
            digest.update(&(part.len() as u64).to_le_bytes());
            digest.update(part);
        }
        digest.finish()
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

/// The attribution of a settled World navigation, recovered before service.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveredNavigationAudit {
    pub principal: ProductNavigationPrincipal,
    pub branch: String,
    pub incarnation: u64,
    pub revision: u64,
    pub rewound: bool,
}

/// A step recorded by the operation that adopted the gesture's commits.
#[derive(Clone, Debug)]
pub(crate) struct AdoptedWorkspaceGroup {
    pub base: u64,
    pub label: Option<Arc<str>>,
}

pub(crate) fn group_label_is_valid(label: &str) -> bool {
    label.len() <= MAXIMUM_WORKSPACE_TEXT_BYTES && !label.chars().any(char::is_control)
}

/// The navigation decision names the exact commit and group label it selects.
pub(crate) fn selects_workspace_gesture(
    decision: &worth_proof::ReferenceMoveDecision,
    commit: u64,
    label: &str,
) -> bool {
    let mut digest = worth_foundational::Sha256Digest::default();
    for part in [&commit.to_le_bytes()[..], label.as_bytes()] {
        digest.update(&(part.len() as u64).to_le_bytes());
        digest.update(part);
    }
    decision.scope.move_kind == worth_proof::ReferenceMoveKind::Navigate
        && decision.abilities.merge
        && decision.draft_digest == digest.finish()
}
