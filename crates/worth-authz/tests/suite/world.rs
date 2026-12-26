//! An in-memory fact world: the second implementation of `FactReader`, standing
//! in for the relational snapshot that implements it in production.

use std::collections::BTreeSet;

use std::collections::BTreeMap;

use worth_authz::{
    Ability, Error, FactReader, FieldRef, Grant, GrantEffect, GrantTarget, PrincipalStatus,
    RelationKind, Rights, RowRef, Witnessing,
};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};
use worth_value::{Timestamp, Value};

pub const MAIN: BranchId = BranchId::new(0);
const LOWEST: EntityId = EntityId::new(TableId::new(0), 0, 0);
const HIGHEST: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);
pub const PARENT: RelationKind = RelationKind::new(1);

/// A principal or group: table 100.
pub fn principal(slot: u64) -> EntityId {
    EntityId::new(TableId::new(100), slot, 0)
}

/// A grant row: table 200.
pub fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(200), slot, 0)
}

/// A settled row: table 300, in the one scope settled rows are in.
pub fn settled(slot: u64) -> RowRef {
    RowRef::new(
        EntityId::new(TableId::new(300), slot, 0),
        ScopeKey::WITNESSED,
    )
}

/// A row of scope `scope`; its entity lives in table `scope`, so the fixture
/// can tell which scope an entity-level deny falls in.
pub fn row(scope: u64, slot: u64) -> RowRef {
    RowRef::new(
        EntityId::new(TableId::new(scope as u32), slot, 0),
        ScopeKey::__from_raw_storage(scope),
    )
}

pub fn at(micros: i64) -> Timestamp {
    Timestamp::from_unix_micros(micros)
}

pub fn rights(abilities: &[Ability]) -> Rights {
    Rights::of(abilities)
}

#[derive(Clone, Debug, Default)]
pub struct FactWorld {
    pub suspended: BTreeSet<EntityId>,
    /// `(member, group)`.
    pub memberships: BTreeSet<(EntityId, EntityId)>,
    /// `(from, relation, to)`: `from` inherits from `to` when the relation
    /// is inheriting.
    pub relations: BTreeSet<(EntityId, RelationKind, EntityId)>,
    pub grants: Vec<Grant>,
    /// Stored field values path-rule predicates read.
    pub fields: BTreeMap<(EntityId, FieldRef), Value>,
    /// Settled rows and the authored rows each was computed from.
    pub settled: BTreeMap<EntityId, Vec<EntityId>>,
    /// Entities outside the scope [`row`] names for them; `None` is deleted.
    pub moved: BTreeMap<EntityId, Option<ScopeKey>>,
    next_grant: u64,
}

impl FactWorld {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn join(&mut self, member: EntityId, group: EntityId) -> &mut Self {
        self.memberships.insert((member, group));
        self
    }

    pub fn relate(&mut self, from: EntityId, to: EntityId) -> &mut Self {
        self.relate_through(from, PARENT, to)
    }

    pub fn relate_through(
        &mut self,
        from: EntityId,
        relation: RelationKind,
        to: EntityId,
    ) -> &mut Self {
        self.relations.insert((from, relation, to));
        self
    }

    pub fn set_field(&mut self, entity: EntityId, field: FieldRef, value: Value) -> &mut Self {
        self.fields.insert((entity, field), value);
        self
    }

    /// Settles `row` from `witnesses`.
    pub fn settle(&mut self, row: RowRef, witnesses: &[EntityId]) -> &mut Self {
        self.settled.insert(row.entity(), witnesses.to_vec());
        self
    }

    pub fn move_to(&mut self, entity: EntityId, scope: Option<ScopeKey>) -> &mut Self {
        self.moved.insert(entity, scope);
        self
    }

    pub fn allow(&mut self, subject: EntityId, granted: &[Ability], target: GrantTarget) -> Grant {
        let id = self.fresh_id();
        self.push(Grant::allow(id, subject, rights(granted), target))
    }

    /// Allows `subject` the `granted` data rights on every row of each of
    /// `scopes`.
    pub fn allow_scopes(&mut self, subject: EntityId, granted: &[Ability], scopes: &[u64]) {
        for &scope in scopes {
            self.allow(
                subject,
                granted,
                GrantTarget::Scope(ScopeKey::__from_raw_storage(scope)),
            );
        }
    }

    pub fn deny(&mut self, subject: EntityId, denied: &[Ability], target: GrantTarget) -> Grant {
        let id = self.fresh_id();
        self.push(Grant::deny(id, subject, rights(denied), target))
    }

    pub fn push(&mut self, grant: Grant) -> Grant {
        self.grants.push(grant);
        grant
    }

    pub fn revoke(&mut self, grant: Grant) {
        self.grants.retain(|held| held.id() != grant.id());
    }

    fn fresh_id(&mut self) -> EntityId {
        self.next_grant += 1;
        grant_id(self.next_grant)
    }
}

impl FactReader for FactWorld {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus {
        if self.suspended.contains(&principal) {
            PrincipalStatus::Suspended
        } else {
            PrincipalStatus::Active
        }
    }

    fn witnesses(&self, row: RowRef, out: &mut Vec<EntityId>) -> Result<Witnessing, Error> {
        if row.scope() != ScopeKey::WITNESSED {
            return Ok(Witnessing::Own);
        }
        out.extend(self.settled.get(&row.entity()).into_iter().flatten());
        Ok(Witnessing::Every)
    }

    fn placement(&self, entity: EntityId) -> Result<Option<ScopeKey>, Error> {
        let home = ScopeKey::__from_raw_storage(u64::from(entity.table().get()));
        Ok(self.moved.get(&entity).copied().unwrap_or(Some(home)))
    }

    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>) {
        let edges = self.memberships.range((member, LOWEST)..=(member, HIGHEST));
        groups.extend(edges.map(|(_, group)| *group));
    }

    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>) {
        let edges = self
            .relations
            .range((entity, relation, LOWEST)..=(entity, relation, HIGHEST));
        targets.extend(edges.map(|(_, _, to)| *to));
    }

    fn relating(&self, entity: EntityId, relation: RelationKind, sources: &mut Vec<EntityId>) {
        let edges = self.relations.iter();
        sources.extend(
            edges
                .filter(|(_, kind, to)| *kind == relation && *to == entity)
                .map(|(from, _, _)| *from),
        );
    }

    fn field(&self, entity: EntityId, field: FieldRef) -> Option<Value> {
        self.fields.get(&(entity, field)).cloned()
    }

    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>) {
        grants.extend(self.grants.iter().filter(|grant| grant.target() == target));
    }

    fn grant(&self, target: GrantTarget, id: EntityId) -> Option<Grant> {
        self.grants
            .iter()
            .find(|grant| grant.id() == id && grant.target() == target)
            .copied()
    }

    /// Conservative: a scope has row denies when an entity deny targets one
    /// of its rows or any entity something inherits from.
    fn scope_has_row_denies(&self, scope: ScopeKey) -> bool {
        self.grants.iter().any(|grant| match grant.target() {
            GrantTarget::Entity(entity) if grant.effect() == GrantEffect::Deny => {
                u64::from(entity.table().get()) == scope.get()
                    || self.relations.iter().any(|(_, _, to)| *to == entity)
            }
            GrantTarget::Entity(_) | GrantTarget::Scope(_) | GrantTarget::Branch(_) => false,
        })
    }
}

/// A small deterministic generator, so sized tests need no seed plumbing.
pub struct Seed(pub u64);

impl Seed {
    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}
