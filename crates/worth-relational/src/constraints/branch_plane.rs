//! The non-rewindable security plane of branches: each branch's protection
//! and its branch grants are home rows keyed by the branch, so undoing,
//! redoing or fast-forwarding the branch never moves them. A fork copies
//! its source's branch grants to itself, each allow clamped to a
//! [`ForkGrantCeiling`] and every deny copied whole, and copies the
//! source's protection, all in the fork's own root delta.

use worth_authz::{BranchProtection, Grant, GrantEffect, GrantTarget, Rights};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::authority::{decode_grant, grant_cell, grant_key};
use crate::rows::{cell, Cell, LoggedWrite, RowKey, RowSpace, Scope, SystemCluster, NO_ITEM};
use crate::Error;

/// The stand-in entity a branch's protection row is keyed by.
const PROTECTED_BRANCHES: TableId = TableId::new(u32::MAX - 3);

/// The most a fork's copied allow grant may give: each copied allow keeps
/// only the abilities the ceiling also holds, and one left with none is
/// not copied. Denies are always copied whole, so a fork never sees more
/// than its source allowed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForkGrantCeiling(Ceiling);

/// No clamp at all, or a clamp to these rights: inheriting everything
/// names no ability list, so an ability added later is inherited too.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Ceiling {
    Unclamped,
    Clamped(Rights),
}

impl ForkGrantCeiling {
    /// Copies every branch grant as it stands, domain abilities included.
    pub fn inherit_all() -> Self {
        Self(Ceiling::Unclamped)
    }

    /// Copies no allow grant; the fork starts with its source's denies.
    pub fn nothing() -> Self {
        Self(Ceiling::Clamped(Rights::NONE))
    }

    /// Copies allow grants clamped to `rights`.
    pub fn at_most(rights: Rights) -> Self {
        Self(Ceiling::Clamped(rights))
    }

    /// `grant` as a fork whose source held it receives it, if at all.
    fn clamp(self, grant: &Grant, fork: BranchId) -> Option<Grant> {
        let target = GrantTarget::Branch(fork);
        let rights = match grant.effect() {
            GrantEffect::Deny => grant.rights(),
            GrantEffect::Allow => match self.0 {
                Ceiling::Unclamped => grant.rights(),
                Ceiling::Clamped(ceiling) => grant.rights().intersect(ceiling),
            },
        };
        if rights.is_empty() {
            return None;
        }
        let mut copied = match grant.effect() {
            GrantEffect::Allow => Grant::allow(grant.id(), grant.subject(), rights, target),
            GrantEffect::Deny => Grant::deny(grant.id(), grant.subject(), rights, target),
        };
        if let Some(at) = grant.valid_from() {
            copied = copied.starting_at(at);
        }
        if let Some(at) = grant.expires_at() {
            copied = copied.expiring_at(at);
        }
        if let Some(parent) = grant.parent_grant() {
            copied = copied.delegated_from(parent);
        }
        Some(if grant.is_delegable() {
            copied.delegable()
        } else {
            copied
        })
    }
}

pub(crate) fn protection_key(branch: BranchId) -> RowKey {
    RowKey::system(
        Scope::Home,
        SystemCluster::BranchProtections,
        EntityId::new(PROTECTED_BRANCHES, branch.get(), 0),
        SchemaAspectId::new(0),
    )
}

/// Every flag of `protection`, in one fixed order: the one codec of a
/// protection, for its home row, the WAL and the checkpoint alike.
pub(crate) fn protection_flags(protection: BranchProtection) -> [bool; 7] {
    [
        protection.forbids_direct_writes(),
        protection.requires_distinct_approver(),
        protection.forbids_delete(),
        protection.forbids_merge_as_source(),
        protection.forbids_merge_into(),
        protection.forbids_branch_from(),
        protection.shares_workspace(),
    ]
}

pub(crate) fn protection_cell(protection: BranchProtection) -> Cell {
    cell(
        protection_flags(protection)
            .into_iter()
            .map(Value::Bool)
            .collect(),
    )
}

/// The protection a protection row holds, every flag of it.
pub(crate) fn protection_of(fields: &[Value]) -> Result<BranchProtection, Error> {
    let mut set = [false; 7];
    if fields.len() != set.len() {
        return Err(Error::Corrupt("branch protection row"));
    }
    for (flag, value) in set.iter_mut().zip(fields) {
        let Value::Bool(on) = value else {
            return Err(Error::Corrupt("branch protection row"));
        };
        *flag = *on;
    }
    Ok(protection_of_flags(set))
}

/// The protection `set` holds, in [`protection_flags`]' order.
pub(crate) fn protection_of_flags(set: [bool; 7]) -> BranchProtection {
    let builders: [fn(BranchProtection) -> BranchProtection; 7] = [
        BranchProtection::forbid_direct_writes,
        BranchProtection::require_distinct_approver,
        BranchProtection::forbid_delete,
        BranchProtection::forbid_merge_as_source,
        BranchProtection::forbid_merge_into,
        BranchProtection::forbid_branch_from,
        BranchProtection::share_workspace,
    ];
    set.iter()
        .zip(builders)
        .filter(|(on, _)| **on)
        .fold(BranchProtection::open(), |protection, (_, set)| {
            set(protection)
        })
}

/// The home writes that give fork `to` the security plane of `from`.
pub(crate) fn fork_plane(
    home: &RowSpace,
    from: BranchId,
    to: BranchId,
    ceiling: ForkGrantCeiling,
) -> Result<Vec<LoggedWrite>, Error> {
    let source = GrantTarget::Branch(from);
    let mut grants = Vec::new();
    let mut undecodable = None;
    home.scan(
        &grant_key(source, NO_ITEM).items_range(),
        |_, row| match decode_grant(source, row.cell()) {
            Ok(grant) => grants.push(grant),
            Err(error) => undecodable = Some(error),
        },
    )?;
    if let Some(error) = undecodable {
        return Err(error);
    }
    let mut writes: Vec<LoggedWrite> = grants
        .iter()
        .filter_map(|grant| ceiling.clamp(grant, to))
        .map(|grant| {
            LoggedWrite::authored(
                grant_key(grant.target(), grant.id()),
                Some(grant_cell(&grant)),
            )
        })
        .collect();
    if let Some(row) = home.get(&protection_key(from))? {
        writes.push(LoggedWrite::authored(
            protection_key(to),
            Some(row.cell().clone()),
        ));
    }
    writes.sort_by_key(|write| write.key);
    Ok(writes)
}

/// The home writes that drop the security plane of `branch`, which is
/// going away: its branch grants and its protection.
pub(crate) fn drop_plane(home: &RowSpace, branch: BranchId) -> Result<Vec<LoggedWrite>, Error> {
    let mut writes = Vec::new();
    home.scan(
        &grant_key(GrantTarget::Branch(branch), NO_ITEM).items_range(),
        |key, _| writes.push(LoggedWrite::authored(*key, None)),
    )?;
    if home.get(&protection_key(branch))?.is_some() {
        writes.push(LoggedWrite::authored(protection_key(branch), None));
    }
    writes.sort_by_key(|write| write.key);
    Ok(writes)
}
