//! The borrowed seam authorization reads facts through.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{EntityId, ScopeKey};
use worth_value::{Timestamp, Value};

use super::{FieldRef, Grant, GrantTarget, RelationKind, RowRef};
use crate::Error;

/// Whether a principal may act at all. Anything but `Active` holds no rights,
/// whatever its grants say.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PrincipalStatus {
    Active,
    Suspended,
    Unknown,
}

/// Whose rights disclose a row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Witnessing {
    /// An authored row: its own.
    Own,
    /// A row settled from others: the rights held on every one of them. An
    /// empty list discloses nothing.
    Every,
}

/// Read access to the authorization facts of one snapshot: principals, group
/// memberships, relation edges and grants.
///
/// The reader owns no decision. It answers what the facts are, and this crate
/// decides what they allow. Every method appends into a caller-owned buffer so
/// one evaluation reuses its allocations. Unless a method specifies an
/// order, order is irrelevant and duplicates are harmless.
pub trait FactReader {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus;

    /// Whose rights disclose `row`. For [`Witnessing::Every`], appends the
    /// authored rows it was settled from, never another settled row.
    /// Settled rows are all in [`ScopeKey::WITNESSED`].
    fn witnesses(&self, row: RowRef, out: &mut Vec<EntityId>) -> Result<Witnessing, Error>;

    /// The partition `entity` is in, or `None` where it is absent.
    fn placement(&self, entity: EntityId) -> Result<Option<ScopeKey>, Error>;

    /// Direct, symmetric links between identities of the same author.
    /// These are never membership edges and convey no rights.
    fn author_links(&self, _principal: EntityId, _links: &mut Vec<EntityId>) {}

    /// The target branch's required groups and their thresholds. No
    /// configuration leaves a BranchGroups requirement unmet.
    fn approval_groups(&self, _branch: worth_id::BranchId) -> Vec<(EntityId, std::num::NonZeroU8)> {
        Vec::new()
    }

    /// Optional exact closure including the principal itself. Like a maintained
    /// membership index, this must cover the reader's own immutable snapshot.
    fn resolved_subjects(&self, _principal: EntityId) -> Option<Arc<BTreeSet<EntityId>>> {
        None
    }

    /// Whether the snapshot has neither entity grants (including denies)
    /// nor inheritance edges. Unknown readers must take the full row walk.
    fn partition_only(&self, _inheriting: &[RelationKind]) -> bool {
        false
    }

    /// The groups `member` (a principal or a group) belongs to directly.
    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>);

    /// The entities `entity` points at through `relation`, directly.
    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>);

    /// The entities that point at `entity` through `relation`, directly: the
    /// inbound hops of a [`PathRule`](crate::PathRule).
    fn relating(&self, entity: EntityId, relation: RelationKind, sources: &mut Vec<EntityId>);

    /// The stored value of `field` of `entity`, or `None` when the entity or
    /// the field is absent: what a path-rule predicate compares.
    fn field(&self, entity: EntityId, field: FieldRef) -> Option<Value>;

    /// Every declared scope once in ascending order (including empty
    /// scopes), and every scope and entity grant grouped by target, with
    /// scope groups in ascending order. Readers without a complete
    /// inventory cannot certify unrestricted reads.
    fn disclosure_grants(&self, _scopes: &mut Vec<ScopeKey>, _grants: &mut Vec<Grant>) -> bool {
        false
    }

    /// Every grant whose target is exactly `target`, expired ones included.
    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>);
    /// May restrict enumeration to the resolved subjects. Access always
    /// verifies membership again before tallying a grant.
    fn grants_for(
        &self,
        target: GrantTarget,
        _subjects: &BTreeSet<EntityId>,
        grants: &mut Vec<Grant>,
    ) {
        self.grants_on(target, grants);
    }

    /// Indexed existence of one branch vote for these subjects. An
    /// unconditional grant needs no evaluation. Conditional candidates
    /// expiring after the audience instant (or without expiry) must
    /// pass the caller's window, purpose and delegation checks.
    /// Return None when the read must track the entire grant range.
    fn branch_vote(
        &self,
        _branch: worth_id::BranchId,
        _subjects: &BTreeSet<EntityId>,
        _ability: super::Ability,
        _effect: super::GrantEffect,
        _at: Timestamp,
        _accept: &mut dyn FnMut(&Grant) -> bool,
    ) -> Option<bool> {
        None
    }

    /// The grant row `id` on `target`, so a delegated grant's parent chain
    /// can be followed: a parent stands on its child's own target, so the
    /// lookup is exact even when copies of one grant share its id on other
    /// targets. Answering `None` withdraws every grant delegated from it:
    /// a reader that cannot look grants up leaves delegated grants
    /// granting nothing, which is safe.
    fn grant(&self, target: GrantTarget, id: EntityId) -> Option<Grant> {
        let _ = (target, id);
        None
    }

    /// Whether a deny grant may target a row of `scope`, or an entity a row of
    /// `scope` inherits from. When this is `false`, a scope-level decision
    /// holds for every row of the scope and partition summaries may be used
    /// whole. Answering `true` is always safe: it only forces row-by-row
    /// decisions.
    fn scope_has_row_denies(&self, scope: ScopeKey) -> bool {
        let _ = scope;
        true
    }

    /// Whether any of `subjects` (a principal and its groups) may hold a
    /// deny grant live at `at`, on any target. When this is `false`, no deny
    /// can reach any request by these subjects, so a decision may stop at
    /// the first targets whose allows cover what it needs instead of
    /// visiting every inherited entity. Answering `true` is always safe: it
    /// only forces the complete traversal that deny dominance needs.
    fn subjects_have_any_deny(&self, subjects: &BTreeSet<EntityId>, at: Timestamp) -> bool {
        let _ = (subjects, at);
        true
    }
}
