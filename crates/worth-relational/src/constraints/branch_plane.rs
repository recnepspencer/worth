//! The non-rewindable security plane of branches: each branch's protection
//! and its branch grants are home rows keyed by the branch, so undoing,
//! redoing or fast-forwarding the branch never moves them. A fork copies
//! its source's branch grants to itself, each allow clamped to a
//! [`ForkGrantCeiling`] and every deny copied whole, and copies the
//! source's protection, all in the fork's own root delta.

use worth_authz::{BranchProtection, Grant, GrantEffect, GrantTarget, Rights};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};

use super::grant_rows::{decode_grant, grant_cell, grant_key};
use crate::rows::{
    BranchSharingRow, LoggedWrite, RowKey, RowRead, RowSpace, SystemCluster, NO_ITEM,
};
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

    /// `grant` as a fork whose source held it receives it, if at all: with
    /// its window, purpose, ceiling and delegation intact. An emergency
    /// elevation stays on the branch the glass was broken on.
    fn clamp(self, grant: &Grant, fork: BranchId) -> Option<Grant> {
        if grant.emergency_branch().is_some() {
            return None;
        }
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
        if let Some(purpose) = grant.purpose() {
            copied = copied.for_purpose(purpose);
        }
        if let Some(ceiling) = grant.ceiling() {
            copied = copied.with_ceiling(ceiling);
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
        SystemCluster::BranchProtections,
        EntityId::new(PROTECTED_BRANCHES, branch.get(), 0),
        SchemaAspectId::new(0),
    )
}

/// `branch`'s protection as `home` stores it: its protection row, else
/// `fallback`, what the branch's sharing stands for. The one reading of a
/// stored protection, for a decision under the writer lock and a tracked
/// one alike, so a branch whose row was removed reads exactly as one that
/// never had a row.
pub(crate) fn stored_protection<R: RowRead + ?Sized>(
    home: &R,
    branch: BranchId,
    fallback: BranchProtection,
) -> Result<BranchProtection, Error> {
    match home.row(&protection_key(branch))? {
        Some(fields) => Ok(BranchSharingRow::decode(&fields)?.protection()),
        None => Ok(fallback),
    }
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
