//! The people, groups and grants a run moves around.

use dst_court::Rng;
use worth_authz::{
    Ability, FieldPolicy, Grant, GrantTarget, Hop, PathRule, RebacPolicy, RelationKind, Rights,
};
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{AspectDecl, Error, RelationDecl, Schema, Tx, MAIN};
use worth_value::Value;

pub(super) const ITEM: TableId = TableId::new(1);
const COUNT: SchemaAspectId = SchemaAspectId::new(1);
const LINK: u32 = 1;
pub(super) const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);
pub(super) const ABILITIES: [Ability; 4] = [
    Ability::Enter,
    Ability::Read,
    Ability::Write,
    Ability::Merge,
];
/// Few enough that rows are rewritten and revoked more than added.
const GRANTS: u64 = 4;

/// Everyone and everything rights are about.
pub(super) struct Cast {
    pub(super) row: EntityId,
    pub(super) people: [EntityId; 2],
    groups: [EntityId; 3],
    /// Spends the step-ups, and holds no rights.
    pub(super) device_holder: EntityId,
}

/// One change to who may do what.
#[derive(Debug)]
pub(super) enum Edit {
    Principal(EntityId, bool),
    Join(EntityId, EntityId),
    Leave(EntityId, EntityId),
    Grant(Grant),
    Revoke(GrantTarget, EntityId),
}

impl Edit {
    pub(super) fn write(&self, tx: &mut Tx) -> Result<(), Error> {
        match self {
            Self::Principal(who, active) => tx.set_principal(*who, *active),
            Self::Join(member, group) => tx.add_member(*member, *group),
            Self::Leave(member, group) => tx.remove_member(*member, *group),
            Self::Grant(grant) => tx.grant(grant),
            Self::Revoke(target, id) => tx.revoke(*target, *id),
        }
    }
}

/// A policy under which the row's link to a group may matter.
pub(super) fn policy(rng: &mut Rng) -> RebacPolicy {
    let rights = Rights::of(&[Ability::Read, Ability::Write]);
    let hop = Hop::out(RelationKind::new(LINK));
    match rng.below(4) {
        0 => RebacPolicy::new(),
        1 => RebacPolicy::new().deny_on_relation(RelationKind::new(LINK), rights),
        2 => RebacPolicy::new().path(PathRule::deny(rights).hop(hop)),
        _ => RebacPolicy::new().path(PathRule::allow(rights).hop(hop)),
    }
}

pub(super) fn schema(policy: &RebacPolicy) -> Schema {
    Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::fields(COUNT, ITEM, &[FieldPolicy::Open]))
        .relation(RelationDecl::new(LINK, ITEM, ITEM))
        .policy(policy.clone())
        .build()
        .expect("the schema is valid")
}

pub(super) fn add_item(tx: &mut Tx) -> Result<EntityId, Error> {
    let item = tx.create(ITEM, 0, SCOPE)?;
    tx.put(item, COUNT, vec![Value::Int(1)])?;
    Ok(item)
}

fn some_rights(rng: &mut Rng) -> Rights {
    let drawn: Vec<_> = (ABILITIES.into_iter())
        .filter(|_| rng.chance(3, 5))
        .collect();
    Rights::of(if drawn.is_empty() { &ABILITIES } else { &drawn })
}

impl Cast {
    /// Creates everyone, with the row linked to a group.
    pub(super) fn assemble(tx: &mut Tx, linked: usize) -> Result<Self, Error> {
        let mut add = || add_item(tx);
        let cast = Self {
            row: add()?,
            people: [add()?, add()?],
            groups: [add()?, add()?, add()?],
            device_holder: add()?,
        };
        for who in cast.people {
            tx.set_principal(who, true)?;
        }
        tx.relate(LINK, cast.row, cast.groups[linked])?;
        Ok(cast)
    }

    /// A change on `branches`, and how it is told.
    pub(super) fn edit(&self, rng: &mut Rng, branches: &[BranchId]) -> Edit {
        let group = rng.index(self.groups.len());
        // Groups only join later ones, so no membership closes a cycle.
        let member = match rng.index(self.people.len() + group) {
            person @ 0..2 => self.people[person],
            earlier => self.groups[earlier - self.people.len()],
        };
        match rng.weighted(&[2, 2, 3, 3, 10]) {
            0 => Edit::Principal(self.people[rng.index(2)], rng.chance(2, 3)),
            1 => Edit::Leave(member, self.groups[group]),
            2 => Edit::Join(member, self.groups[group]),
            3 => {
                let id = self.grant_id(rng.below(GRANTS));
                Edit::Revoke(self.target(rng, branches), id)
            }
            _ => Edit::Grant(self.grant(rng, branches)),
        }
    }

    fn grant_id(&self, slot: u64) -> EntityId {
        EntityId::new(TableId::new(95), 1 + slot, 0)
    }

    fn target(&self, rng: &mut Rng, branches: &[BranchId]) -> GrantTarget {
        match rng.weighted(&[3, 1, 4]) {
            0 => GrantTarget::Scope(SCOPE),
            1 => GrantTarget::Entity(self.row),
            _ => GrantTarget::Branch(branches[rng.index(branches.len())]),
        }
    }

    fn usual(&self, slot: u64) -> (EntityId, GrantTarget) {
        match slot {
            0 => (self.groups[0], GrantTarget::Scope(SCOPE)),
            1 => (self.people[0], GrantTarget::Scope(SCOPE)),
            2 => (self.people[1], GrantTarget::Branch(MAIN)),
            _ => (self.groups[1], GrantTarget::Branch(MAIN)),
        }
    }

    fn grant(&self, rng: &mut Rng, branches: &[BranchId]) -> Grant {
        let slot = rng.below(GRANTS);
        let id = self.grant_id(slot);
        // Mostly who and what the slot was always for, so that a write is
        // often the same grant with other terms.
        let (who, target) = if rng.chance(2, 3) {
            self.usual(slot)
        } else {
            let who = match rng.index(6) {
                group @ 0..3 => self.groups[group],
                person => self.people[person % 2],
            };
            (who, self.target(rng, branches))
        };
        let rights = some_rights(rng);
        let grant = if rng.chance(1, 3) {
            Grant::deny(id, who, rights, target)
        } else {
            let grant = Grant::allow(id, who, rights, target);
            let grant = if rng.chance(1, 3) {
                grant.delegable()
            } else {
                grant
            };
            match slot {
                1.. if rng.chance(1, 3) => grant.delegated_from(self.grant_id(slot - 1)),
                _ => grant,
            }
        };
        match target {
            _ if rng.chance(4, 5) => grant,
            GrantTarget::Branch(branch) => grant.emergency(branch),
            _ => grant.emergency(branches[rng.index(branches.len())]),
        }
    }
}

/// The rights a fork may keep of an allow.
pub(super) fn ceiling(rng: &mut Rng) -> Rights {
    match rng.below(4) {
        0 => Rights::NONE,
        _ => some_rights(rng),
    }
}
