//! Grant rows: where a grant on each kind of target is keyed among the
//! home's rows, and every field of it as its row stores it.

use worth_authz::{Ability, AbilityId, Grant, GrantEffect, GrantTarget, PurposeId, Rights};
use worth_id::{BranchId, Domain, EntityId, SchemaAspectId, ScopeKey, SystemTable, TableId};
use worth_value::Value;

use crate::rows::{Cell, GrantRow, RowKey, SystemCluster, NO_ITEM};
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
pub(crate) fn rights_masks(rights: Rights) -> (u64, u64) {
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

/// Whether built-in mask `builtin` sets a bit no built-in ability of this
/// build holds, as a row a newer build or a corrupt image wrote would.
fn unknown_builtin(builtin: u64) -> bool {
    let known = u32::try_from(Ability::ALL.len()).unwrap_or(u32::MAX);
    builtin.checked_shr(known).unwrap_or(0) != 0
}

/// The rights the masks hold. A built-in bit this build does not know is
/// dropped, which narrows an allow; a deny refuses it at [`decode_grant`].
pub(crate) fn rights_of(builtin: u64, custom: u64) -> Rights {
    let mut abilities: Vec<Ability> = Ability::ALL
        .iter()
        .enumerate()
        .filter(|(bit, _)| builtin >> bit & 1 == 1)
        .map(|(_, a)| *a)
        .collect();
    abilities.extend(
        (0..AbilityId::CAPACITY)
            .filter(|bit| custom >> bit & 1 == 1)
            .filter_map(AbilityId::new)
            .map(Ability::Custom),
    );
    Rights::of(&abilities)
}

/// A grant as its row.
pub(crate) fn grant_cell(grant: &Grant) -> Cell {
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

/// The grant on `target` a grant row holds, every field of it. A deny
/// holding a built-in bit this build does not know is refused as corrupt:
/// dropping the bit would narrow the deny and open what it withholds.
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
    if !allow && unknown_builtin(builtin) {
        return Err(Error::Corrupt(
            "a deny grant row holds an unknown built-in ability",
        ));
    }
    let rights = rights_of(builtin, custom);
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
    match GrantRow::decode(fields) {
        Ok(GrantRow {
            id: _,
            subject: _,
            builtin: _,
            allow,
            expires_at: _,
            custom: _,
            valid_from: _,
            parent: _,
            delegable: _,
            purpose: _,
            ceiling: _,
            emergency: _,
        }) => allow,
        Err(_) => false,
    }
}
