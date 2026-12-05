//! The changes of a merge that installed authority rules read, as a reviewer is
//! shown them: a membership, a role, a site link or a field a policy path or
//! capability tests, and the rules whose decisions it moves.
//!
//! Which rules read which kinds of record is installed declaration meaning, and
//! the host's authorization-impact analysis decides it; a draft only carries
//! what it attached.
use super::change::WorthQuerySemanticChange;
use super::outcome::WorthQueryMergePreview;
use super::review_packet::WorthQueryReviewPacket;

/// One change of a record whose kind installed authority rules read.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryAuthorityChange {
    change: WorthQuerySemanticChange,
    rules: Vec<String>,
}

impl WorthQueryAuthorityChange {
    /// `rules` names every installed ability policy and capability that reads
    /// the changed record's kind, as the host's impact analysis lists them.
    pub fn new(change: WorthQuerySemanticChange, rules: Vec<String>) -> Self {
        Self { change, rules }
    }

    pub const fn change(&self) -> &WorthQuerySemanticChange {
        &self.change
    }

    /// Who may do what moves with this change: these rules' decisions read it.
    pub fn rules(&self) -> &[String] {
        &self.rules
    }
}

/// Every change of a draft that moves an installed authority rule's decisions.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryAuthorizationImpact {
    changes: Vec<WorthQueryAuthorityChange>,
}

impl WorthQueryAuthorizationImpact {
    /// `None` where no change moves any rule.
    pub fn of(changes: Vec<WorthQueryAuthorityChange>) -> Option<Self> {
        (!changes.is_empty()).then_some(Self { changes })
    }

    pub fn changes(&self) -> &[WorthQueryAuthorityChange] {
        &self.changes
    }
}

impl WorthQueryMergePreview {
    /// The changes that move who may do what, where any does.
    pub const fn authorization_impact(&self) -> Option<&WorthQueryAuthorizationImpact> {
        self.authorization.as_ref()
    }

    /// What the target itself changed since the preview's comparison base,
    /// where its host diffed it in the same admitted preview. A disputed
    /// comparison base cannot supply an exact diff.
    pub fn target_changes(&self) -> Option<&[WorthQuerySemanticChange]> {
        self.target_changes.as_deref()
    }

    /// The preview, with the target's own changes since its comparison base.
    pub fn with_target_changes(
        mut self,
        since_base: Option<Vec<super::WorthQuerySemanticChange>>,
    ) -> Self {
        self.target_changes = since_base;
        self
    }

    /// The preview, with the authorization impact its host found of its changes.
    pub fn with_authorization_impact(
        mut self,
        impact: Option<WorthQueryAuthorizationImpact>,
    ) -> Self {
        self.authorization = impact;
        self
    }
}

impl WorthQueryReviewPacket {
    /// The changes of the sealed draft that move who may do what, where any
    /// does. Derived from the changes the digest covers.
    pub const fn authorization_impact(&self) -> Option<&WorthQueryAuthorizationImpact> {
        self.authorization.as_ref()
    }

    /// The packet, with the authorization impact its host found of its changes.
    pub fn with_authorization_impact(
        mut self,
        impact: Option<WorthQueryAuthorizationImpact>,
    ) -> Self {
        self.authorization = impact;
        self
    }
}
