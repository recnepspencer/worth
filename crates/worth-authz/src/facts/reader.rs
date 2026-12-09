//! The borrowed seam authorization reads facts through.

use worth_id::{EntityId, ScopeKey};

use super::{Grant, GrantTarget, RelationKind};

/// Whether a principal may act at all. Anything but `Active` holds no rights,
/// whatever its grants say.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PrincipalStatus {
    Active,
    Suspended,
    Unknown,
}

/// Read access to the authorization facts of one snapshot: principals, group
/// memberships, relation edges and grants.
///
/// The reader owns no decision. It answers what the facts are, and this crate
/// decides what they allow. Every method appends into a caller-owned buffer so
/// one evaluation reuses its allocations; order is irrelevant and duplicates
/// are harmless.
pub trait FactReader {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus;

    /// The groups `member` (a principal or a group) belongs to directly.
    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>);

    /// The entities `entity` points at through `relation`, directly.
    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>);

    /// Every grant whose target is exactly `target`, expired ones included.
    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>);

    /// Whether a deny grant may target a row of `scope`, or an entity a row of
    /// `scope` inherits from. When this is `false`, a scope-level decision
    /// holds for every row of the scope and partition summaries may be used
    /// whole. Answering `true` is always safe: it only forces row-by-row
    /// decisions.
    fn scope_has_row_denies(&self, scope: ScopeKey) -> bool {
        let _ = scope;
        true
    }
}
