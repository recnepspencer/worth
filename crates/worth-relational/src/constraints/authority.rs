//! Authorization facts as home rows, read back through
//! [`FactReader`]. Principals, memberships and grants are home rows so one
//! revocation reaches every branch at once; relation facts are the branch's
//! own edges. A transaction reads them through its tracked drafts, so a
//! concurrent revocation conflicts the write that relied on the old grant.

use worth_authz::{
    Ability, FactReader, Grant, GrantEffect, GrantTarget, PrincipalStatus, RelationKind, Rights,
};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::graph::out_range;
use crate::rows::{cell, Cell, RowKey, RowRead, Scope, SystemCluster, NO_ITEM, PRESENCE};
use crate::Error;

/// Stand-in entity ids for scope and branch grant targets.
const SCOPE_TARGETS: TableId = TableId::new(u32::MAX - 1);
const BRANCH_TARGETS: TableId = TableId::new(u32::MAX - 2);

pub(crate) fn principal_key(principal: EntityId) -> RowKey {
    RowKey::system(Scope::Home, SystemCluster::Principals, principal, PRESENCE)
}

pub(crate) fn membership_key(member: EntityId, group: EntityId) -> RowKey {
    RowKey::system(Scope::Home, SystemCluster::Memberships, member, PRESENCE).with_item(group)
}

fn target_slot(target: GrantTarget) -> (EntityId, u32) {
    match target {
        GrantTarget::Entity(entity) => (entity, 0),
        GrantTarget::Scope(scope) => (EntityId::new(SCOPE_TARGETS, scope.get(), 0), 1),
        GrantTarget::Branch(branch) => (EntityId::new(BRANCH_TARGETS, branch.get(), 0), 2),
    }
}

pub(crate) fn grant_key(target: GrantTarget, grant: EntityId) -> RowKey {
    let (entity, tag) = target_slot(target);
    RowKey::system(
        Scope::Home,
        SystemCluster::HomeGrants,
        entity,
        SchemaAspectId::new(tag),
    )
    .with_item(grant)
}

fn grants_range(target: GrantTarget) -> std::ops::RangeInclusive<RowKey> {
    grant_key(target, NO_ITEM).items_range()
}

fn rights_mask(rights: Rights) -> u64 {
    Ability::ALL
        .iter()
        .enumerate()
        .filter(|(_, ability)| rights.contains(**ability))
        .map(|(bit, _)| 1 << bit)
        .sum()
}

fn rights_of(mask: u64) -> Rights {
    let abilities: Vec<Ability> = Ability::ALL
        .iter()
        .enumerate()
        .filter(|(bit, _)| mask >> bit & 1 == 1)
        .map(|(_, a)| *a)
        .collect();
    Rights::of(&abilities)
}

pub(crate) fn grant_cell(grant: &Grant) -> Cell {
    let expiry = grant
        .expires_at()
        .map_or(Value::Bool(false), Value::Timestamp);
    cell(vec![
        Value::Entity(grant.id()),
        Value::Entity(grant.subject()),
        Value::UInt(rights_mask(grant.rights())),
        Value::Bool(grant.effect() == GrantEffect::Allow),
        expiry,
    ])
}

fn decode_grant(target: GrantTarget, fields: &[Value]) -> Result<Grant, Error> {
    let corrupt = Error::Corrupt("grant row");
    let [Value::Entity(id), Value::Entity(subject), Value::UInt(mask), Value::Bool(allow), expiry] =
        fields
    else {
        return Err(corrupt);
    };
    let rights = rights_of(*mask);
    let grant = if *allow {
        Grant::allow(*id, *subject, rights, target)
    } else {
        Grant::deny(*id, *subject, rights, target)
    };
    Ok(match expiry {
        Value::Timestamp(at) => grant.expiring_at(*at),
        _ => grant,
    })
}

/// The facts of one branch: home rows `H` and branch rows `B`.
pub(crate) struct Facts<'a, H: RowRead + ?Sized, B: RowRead + ?Sized> {
    pub(crate) home: &'a H,
    pub(crate) branch: &'a B,
}

impl<H: RowRead + ?Sized, B: RowRead + ?Sized> FactReader for Facts<'_, H, B> {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus {
        match self.home.row(&principal_key(principal)).as_deref() {
            Some([Value::Bool(true)]) => PrincipalStatus::Active,
            Some(_) => PrincipalStatus::Suspended,
            None => PrincipalStatus::Unknown,
        }
    }

    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>) {
        let range = membership_key(member, NO_ITEM).items_range();
        self.home
            .rows(&range, &mut |key, _| groups.push(key.item()));
    }

    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>) {
        self.branch
            .rows(&out_range(entity, relation.get()), &mut |key, _| {
                targets.push(key.item())
            });
    }

    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>) {
        self.home.rows(&grants_range(target), &mut |_, fields| {
            grants.extend(decode_grant(target, fields).ok())
        });
    }
}

/// A principal's status row.
pub(crate) fn principal_cell(active: bool) -> Cell {
    cell(vec![Value::Bool(active)])
}
