//! The non-rewindable security plane of branches: each branch's protection
//! and its branch grants are home rows keyed by the branch, so undoing,
//! redoing or fast-forwarding the branch never moves them. A fork copies
//! its source's branch grants to itself, each allow clamped to a
//! [`ForkGrantCeiling`] and every deny copied whole, and copies the
//! source's protection, all in the fork's own root delta.

use worth_authz::{BranchProtection, Grant, GrantEffect, GrantParts, GrantTarget, Rights};
use worth_id::{BranchId, EntityId, SchemaAspectId, SystemTable, TableId};

use super::grant_rows::{decode_grant, grant_cell, grant_key};
use crate::rows::{
    BranchSharingRow, LoggedWrite, RowKey, RowRead, RowSpace, SystemCluster, NO_ITEM,
};
use crate::Error;

/// The stand-in entity a branch's protection row is keyed by.
const PROTECTED_BRANCHES: TableId = SystemTable::ProtectedBranches.table();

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

    /// `grant` as fork `fork` of the branch that held it receives it, if
    /// at all: on the fork, with its window, purpose, ceiling and
    /// delegation intact. A deny is copied whole and an allow keeps only
    /// what the ceiling holds; one left with nothing is not copied. An
    /// emergency elevation stays on the branch the glass was broken on.
    ///
    /// The grant is taken apart field by field with no rest pattern, so a
    /// field added to [`Grant`] stops this compiling until the fork copy
    /// decides it.
    pub fn clamp(self, grant: &Grant, fork: BranchId) -> Option<Grant> {
        let GrantParts {
            id,
            subject,
            rights,
            target: _,
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency,
        } = grant.parts();
        if emergency.is_some() {
            return None;
        }
        let rights = match (effect, self.0) {
            (GrantEffect::Deny, _) | (GrantEffect::Allow, Ceiling::Unclamped) => rights,
            (GrantEffect::Allow, Ceiling::Clamped(at_most)) => rights.intersect(at_most),
        };
        if rights.is_empty() {
            return None;
        }
        Some(Grant::from_parts(GrantParts {
            id,
            subject,
            rights,
            target: GrantTarget::Branch(fork),
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency: None,
        }))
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
