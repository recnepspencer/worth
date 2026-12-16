//! Grant rows: where a grant on each kind of target is keyed among the
//! home's rows, and every field of it as its row stores it.

use worth_authz::{Ability, AbilityId, Grant, GrantEffect, GrantTarget, PurposeId, Rights};
use worth_id::{BranchId, Domain, EntityId, SchemaAspectId, ScopeKey, SystemTable, TableId};
use worth_value::Value;

use crate::rows::{
    cell, Cell, GrantRow, RowChange, RowKey, RowSpace, Scope, SystemCluster, AUTHORED, NO_ITEM,
    PRESENCE,
};
use crate::schema::Schema;
use crate::Error;

/// The grant id a governance label names in every home.
pub fn grant_named(label: &[u8]) -> EntityId {
    EntityId::new(
        SystemTable::HostGrants.table(),
        Domain::Grant.slot(label),
        0,
    )
}

pub(crate) fn check_grant_target(schema: &Schema, target: GrantTarget) -> Result<(), Error> {
    if let GrantTarget::Entity(entity) = target
        && schema.classes().child(entity.table()).is_some()
    {
        return Err(Error::CoDisclosedGrant { entity });
    }
    Ok(())
}

/// Stand-in entity ids for scope and branch grant targets.
const SCOPE_TARGETS: TableId = SystemTable::ScopeTargets.table();
const BRANCH_TARGETS: TableId = SystemTable::BranchTargets.table();

/// The aspect tag of grants that target one entity.
pub(super) const ENTITY_TARGET: SchemaAspectId = SchemaAspectId::new(0);

pub(super) fn target_slot(target: GrantTarget) -> (EntityId, u32) {
    match target {
        GrantTarget::Entity(entity) => (entity, ENTITY_TARGET.get()),
        GrantTarget::Scope(scope) => (EntityId::new(SCOPE_TARGETS, scope.get(), 0), 1),
        GrantTarget::Branch(branch) => (EntityId::new(BRANCH_TARGETS, branch.get(), 0), 2),
    }
}

pub(super) fn target_of(key: RowKey) -> Result<GrantTarget, Error> {
    let slot = key.entity();
    match key.aspect().get() {
        0 => Ok(GrantTarget::Entity(slot)),
        1 => Ok(GrantTarget::Scope(ScopeKey::new(slot.slot()))),
        2 => Ok(GrantTarget::Branch(BranchId::new(slot.slot()))),
        _ => Err(Error::Corrupt("initial grant target")),
    }
}

pub(super) fn scope_key(scope: ScopeKey) -> RowKey {
    let (entity, _) = target_slot(GrantTarget::Scope(scope));
    RowKey::system(SystemCluster::DisclosureScopes, entity, PRESENCE)
}

/// A scope is declared by its first grant, even before a row exists.
/// Never infer these from placements or retire them with the last grant:
/// a retained or rewound commit may still contain rows in that scope.
pub(crate) fn declare_scopes(home: &RowSpace, changes: &mut Vec<RowChange>) -> Result<(), Error> {
    let mut previous = None;
    let mut declarations = Vec::new();
    for change in changes.iter() {
        if change.key.cluster() == SystemCluster::HomeGrants.id()
            && change.after.is_some()
            && let GrantTarget::Scope(scope) = target_of(change.key)?
            && scope.get() != 0
            && previous != Some(scope)
        {
            previous = Some(scope);
            let key = scope_key(scope);
            if home.get(&key)?.is_none() {
                declarations.push(RowChange {
                    key,
                    before: None,
                    after: Some(cell(Vec::new())),
                    phase: AUTHORED,
                });
            }
        }
    }
    changes.extend(declarations);
    Ok(())
}

/// The branch the grant row at `key` targets, when it targets a branch.
pub(super) fn granted_branch(key: &RowKey) -> Option<BranchId> {
    let slot = key.entity();
    (slot.table() == BRANCH_TARGETS).then(|| BranchId::new(slot.slot()))
}

pub(crate) fn grant_key(target: GrantTarget, grant: EntityId) -> RowKey {
    let (entity, tag) = target_slot(target);
    RowKey::system(SystemCluster::HomeGrants, entity, SchemaAspectId::new(tag)).with_item(grant)
}

pub(super) fn grants_range(target: GrantTarget) -> std::ops::RangeInclusive<RowKey> {
    grant_key(target, NO_ITEM).items_range()
}

/// A grant's rights as its built-in and custom bit masks.
pub fn rights_masks(rights: Rights) -> (u64, u64) {
    rights
        .iter()
        .fold((0, 0), |(builtin, custom), ability| match ability {
            Ability::Custom(id) => (builtin, custom | 1 << id.get()),
            builtin_ability @ (Ability::Read
            | Ability::ReadSensitive
            | Ability::Reveal
            | Ability::Write
            | Ability::Merge
            | Ability::Approve
            | Ability::Enter
            | Ability::Commit
            | Ability::Fork
            | Ability::Protect
            | Ability::BreakGlass
            | Ability::Delete) => {
                let bit = Ability::ALL
                    .iter()
                    .position(|a| *a == builtin_ability)
                    .unwrap_or(0);
                (builtin | 1 << bit, custom)
            }
        })
}

/// Decode every set bit or reject the whole mask. Dropping even one
/// unknown right can turn a persisted deny into permission.
pub fn rights_of(mut builtin: u64, mut custom: u64) -> Result<Rights, Error> {
    let mut rights = Rights::NONE;
    for ability in Ability::ALL {
        if builtin & 1 != 0 {
            rights = rights.with(ability);
        }
        builtin >>= 1;
    }
    if builtin != 0 {
        return Err(Error::Corrupt("unknown built-in ability"));
    }
    while custom != 0 {
        let id = AbilityId::new(custom.trailing_zeros())
            .ok_or(Error::Corrupt("unknown custom ability"))?;
        rights = rights.with(Ability::Custom(id));
        custom &= custom - 1;
    }
    Ok(rights)
}

/// A grant as its row.
pub fn grant_cell(grant: &Grant) -> Cell {
    let (builtin, custom) = rights_masks(grant.rights());
    GrantRow {
        id: grant.id(),
        subject: grant.subject(),
        builtin,
        allow: grant.effect() == GrantEffect::Allow,
        expires_at: grant.expires_at(),
        custom,
        valid_from: grant.valid_from(),
        parent: grant.parent_grant(),
        delegable: grant.is_delegable(),
        purpose: grant.purpose().map(PurposeId::get),
        ceiling: grant.ceiling(),
        emergency: grant.emergency_branch().map(BranchId::get),
    }
    .cell()
}

/// The grant the home grant row `cell` at `key` holds.
pub fn grant_at(key: RowKey, cell: &[Value]) -> Result<Grant, Error> {
    decode_grant(target_of(key)?, cell)
}

/// Every grant in force in `home` and its row's key: on rows and scopes,
/// and on each branch as its partition holds it, without the ones a branch
/// shadows.
pub fn each_grant(home: &RowSpace, mut each: impl FnMut(RowKey, Grant)) -> Result<(), Error> {
    let range = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
    home.scan_while(&range, |key, row| {
        each(*key, grant_at(*key, row.cell())?);
        Ok(true)
    })?;
    for branch in home.grant_branches() {
        let target = GrantTarget::Branch(branch);
        let mut rows = Vec::new();
        home.branch_grants(branch, None, |_, row| rows.push(row))?;
        for row in rows {
            let grant = decode_grant(target, row.cell())?;
            each(grant_key(target, grant.id()), grant);
        }
    }
    Ok(())
}

/// The grant on `target` a grant row holds, every field of it.
pub(crate) fn decode_grant(target: GrantTarget, fields: &[Value]) -> Result<Grant, Error> {
    let GrantRow {
        id,
        subject,
        builtin,
        allow,
        expires_at,
        custom,
        valid_from,
        parent,
        delegable,
        purpose,
        ceiling,
        emergency,
    } = GrantRow::decode(fields)?;
    let rights = rights_of(builtin, custom)?;
    let mut grant = if allow {
        Grant::allow(id, subject, rights, target)
    } else {
        Grant::deny(id, subject, rights, target)
    };
    if let Some(at) = expires_at {
        grant = grant.expiring_at(at);
    }
    if let Some(at) = valid_from {
        grant = grant.starting_at(at);
    }
    if let Some(parent) = parent {
        grant = grant.delegated_from(parent);
    }
    if delegable {
        grant = grant.delegable();
    }
    if let Some(purpose) = purpose {
        grant = grant.for_purpose(PurposeId::new(purpose));
    }
    if let Some(ceiling) = ceiling {
        grant = grant.with_ceiling(ceiling);
    }
    if let Some(branch) = emergency {
        grant = grant.emergency(BranchId::new(branch));
    }
    Ok(grant)
}

/// Whether a grant row is a readable allow; any other row may deny.
pub(super) fn readable_allow(fields: &[Value]) -> bool {
    GrantRow::decode(fields)
        .is_ok_and(|row| row.allow && rights_of(row.builtin, row.custom).is_ok())
}
