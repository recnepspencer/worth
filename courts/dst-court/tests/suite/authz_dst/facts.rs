//! The simulated ReBAC world: principal standing, group membership,
//! entity relations and grant rows, read through `FactReader` either with
//! the conservative default vouchers (forcing the complete decision path)
//! or with honest ones (opening the early-exit path).

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{
    Error, FactReader, FieldRef, Grant, GrantEffect, GrantTarget, PrincipalStatus, RelationKind,
    RowRef, Witnessing,
};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_value::{Timestamp, Value};

pub const PRINCIPALS: u64 = 5;
pub const GROUPS: u64 = 4;
pub const ENTITIES: u64 = 10;
pub const SCOPES: u64 = 3;
pub const PARENT: RelationKind = RelationKind::new(1);
pub const CONTAINS: RelationKind = RelationKind::new(2);
pub const CONFLICT: RelationKind = RelationKind::new(5);

pub fn principal(i: u64) -> EntityId {
    EntityId::new(TableId::new(99), i, 0)
}
pub fn group(i: u64) -> EntityId {
    EntityId::new(TableId::new(97), i, 0)
}
pub fn entity(i: u64) -> EntityId {
    EntityId::new(TableId::new(10), i, 0)
}
pub fn row(i: u64) -> RowRef {
    RowRef::new(entity(i), ScopeKey::__from_raw_storage(i % SCOPES))
}
pub fn at(micros: i64) -> Timestamp {
    Timestamp::from_unix_micros(micros)
}

#[derive(Clone, Debug, Default)]
pub struct World {
    pub status: BTreeMap<EntityId, PrincipalStatus>,
    /// `(member, group)`.
    pub member_of: BTreeSet<(EntityId, EntityId)>,
    /// `(entity, relation, target)`.
    pub related: BTreeSet<(EntityId, RelationKind, EntityId)>,
    pub grants: BTreeMap<EntityId, Grant>,
}

impl World {
    /// Grants on `target`, expired ones included, in id order.
    pub fn grants_on_target(&self, target: GrantTarget) -> impl Iterator<Item = &Grant> {
        self.grants.values().filter(move |g| g.target() == target)
    }

    pub fn targets(
        &self,
        from: EntityId,
        relation: RelationKind,
    ) -> impl Iterator<Item = EntityId> + '_ {
        self.related
            .iter()
            .filter(move |(e, r, _)| *e == from && *r == relation)
            .map(|(_, _, t)| *t)
    }
}

impl FactReader for World {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus {
        self.status
            .get(&principal)
            .copied()
            .unwrap_or(PrincipalStatus::Unknown)
    }
    fn witnesses(&self, _: RowRef, _: &mut Vec<EntityId>) -> Result<Witnessing, Error> {
        Ok(Witnessing::Own)
    }
    fn placement(&self, entity: EntityId) -> Result<Option<ScopeKey>, Error> {
        Ok(Some(row(entity.slot()).scope()))
    }
    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>) {
        groups.extend(
            self.member_of
                .iter()
                .filter(|(m, _)| *m == member)
                .map(|(_, g)| *g),
        );
    }
    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>) {
        targets.extend(self.targets(entity, relation));
    }
    fn relating(&self, entity: EntityId, relation: RelationKind, sources: &mut Vec<EntityId>) {
        sources.extend(
            self.related
                .iter()
                .filter(|(_, r, t)| *t == entity && *r == relation)
                .map(|(e, _, _)| *e),
        );
    }
    fn field(&self, _: EntityId, _: FieldRef) -> Option<Value> {
        None
    }
    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>) {
        grants.extend(self.grants_on_target(target).copied());
    }
    fn grant(&self, target: GrantTarget, id: EntityId) -> Option<Grant> {
        self.grants
            .get(&id)
            .filter(|g| g.target() == target)
            .copied()
    }
}

/// The same world with truthful vouchers: subjects with no live deny take
/// the early-exit path, and scopes free of entity denies can be decided
/// whole.
pub struct Honest<'a>(pub &'a World);

impl FactReader for Honest<'_> {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus {
        self.0.principal_status(principal)
    }
    fn witnesses(&self, row: RowRef, out: &mut Vec<EntityId>) -> Result<Witnessing, Error> {
        self.0.witnesses(row, out)
    }
    fn placement(&self, entity: EntityId) -> Result<Option<ScopeKey>, Error> {
        self.0.placement(entity)
    }
    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>) {
        self.0.groups_of(member, groups)
    }
    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>) {
        self.0.related(entity, relation, targets)
    }
    fn relating(&self, entity: EntityId, relation: RelationKind, sources: &mut Vec<EntityId>) {
        self.0.relating(entity, relation, sources)
    }
    fn field(&self, entity: EntityId, field: FieldRef) -> Option<Value> {
        self.0.field(entity, field)
    }
    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>) {
        self.0.grants_on(target, grants)
    }
    fn grant(&self, target: GrantTarget, id: EntityId) -> Option<Grant> {
        self.0.grant(target, id)
    }
    fn scope_has_row_denies(&self, _scope: ScopeKey) -> bool {
        // Any entity deny may be inherited into any scope: stay conservative.
        self.0.grants.values().any(|g| {
            g.effect() == GrantEffect::Deny && matches!(g.target(), GrantTarget::Entity(_))
        })
    }
    fn subjects_have_any_deny(&self, subjects: &BTreeSet<EntityId>, at: Timestamp) -> bool {
        self.0.grants.values().any(|g| {
            g.effect() == GrantEffect::Deny && g.is_live_at(at) && subjects.contains(&g.subject())
        })
    }
}
