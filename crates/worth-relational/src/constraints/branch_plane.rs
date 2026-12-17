//! The non-rewindable security plane of branches: each branch's protection
//! and its branch grants are home rows keyed by the branch, so undoing,
//! redoing or fast-forwarding the branch never moves them. A fork shares
//! its source grant roots, each inherited allow clamped on lookup to a
//! [`ForkGrantCeiling`] and every deny copied whole, and copies the
//! source's protection, all in the fork's own root delta.

use worth_authz::{
    AbilityId, BranchProtection, Grant, GrantEffect, GrantParts, GrantTarget, Rights,
};
use worth_id::{BranchId, EntityId, SchemaAspectId, SystemTable, TableId};

use crate::rows::{BranchSharingRow, LoggedWrite, RowKey, RowRead, RowSpace, SystemCluster};
use crate::Error;

/// The stand-in entity a branch's protection row is keyed by.
const PROTECTED_BRANCHES: TableId = SystemTable::ProtectedBranches.table();

/// The most a fork's copied allow grant may give: each copied allow keeps
/// only the abilities the ceiling also holds, and one left with none is
/// not copied. Denies are always copied whole, so a fork never sees more
/// than its source allowed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ForkGrantCeiling(Ceiling);

/// The head of an unclamped ceiling in a fork's record: no set of rights
/// has every built-in bit.
const UNCLAMPED: (u64, u64) = (u64::MAX, u64::MAX);

/// No clamp at all, or a clamp to these rights: inheriting everything
/// names no ability list, so an ability added later is inherited too.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Ceiling {
    Unclamped,
    Clamped(Rights),
}

impl ForkGrantCeiling {
    /// The rights a copied allow keeps, or `None` when it keeps them all.
    pub(crate) fn kept(&self) -> Option<&Rights> {
        match &self.0 {
            Ceiling::Unclamped => None,
            Ceiling::Clamped(rights) => Some(rights),
        }
    }

    /// The ceiling as a fork's record stores it: a head of every bit of
    /// both words when unclamped, else of the built-in bits kept and how
    /// many domain abilities follow it, by ascending digest.
    pub(crate) fn stored(&self) -> ((u64, u64), &[AbilityId]) {
        let Some(rights) = self.kept() else {
            return (UNCLAMPED, &[]);
        };
        let domain = rights.domain();
        let count = u64::try_from(domain.len()).unwrap_or(u64::MAX);
        ((u64::from(rights.builtin_bits()), count), domain)
    }

    /// How many domain digests follow `head` in a fork's record, or `None`
    /// when no ceiling stores it.
    pub(crate) fn stored_count(head: (u64, u64)) -> Option<usize> {
        if head == UNCLAMPED {
            return Some(0);
        }
        usize::try_from(head.1)
            .ok()
            .filter(|count| *count <= Rights::DOMAIN_CAPACITY)
    }

    /// The ceiling a fork's record stores as `head` and the `domain`
    /// digests after it, or `None` when they store no valid set of rights.
    pub(crate) fn from_stored(head: (u64, u64), domain: Vec<u64>) -> Option<Self> {
        if head == UNCLAMPED {
            return domain.is_empty().then(Self::inherit_all);
        }
        Rights::from_stored(head.0, domain).map(Self::at_most)
    }

    /// Copies every branch grant as it stands, domain abilities included.
    pub fn inherit_all() -> Self {
        Self(Ceiling::Unclamped)
    }

    /// Copies no allow grant; the fork starts with its source's denies.
    pub fn nothing() -> Self {
        Self::at_most(Rights::NONE)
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
    pub fn clamp(&self, grant: &Grant, fork: BranchId) -> Option<Grant> {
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
        let rights = match (effect, &self.0) {
            (GrantEffect::Deny, _) | (GrantEffect::Allow, Ceiling::Unclamped) => rights,
            (GrantEffect::Allow, Ceiling::Clamped(at_most)) => rights.intersect(*at_most),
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

pub fn protection_key(branch: BranchId) -> RowKey {
    RowKey::system(
        SystemCluster::BranchProtections,
        EntityId::new(PROTECTED_BRANCHES, branch.get(), 0),
        SchemaAspectId::new(0),
    )
}

pub(crate) fn approval_groups_key(branch: BranchId) -> RowKey {
    RowKey::system(
        SystemCluster::ApprovalGroups,
        protection_key(branch).entity(),
        SchemaAspectId::new(0),
    )
}

/// Canonical pairs in group order. Missing rows refuse a group quorum;
/// malformed ones invalidate the whole decision through Facts::settle.
pub fn decode_approval_groups(
    row: &crate::rows::StoredCell,
) -> Result<Vec<(EntityId, std::num::NonZeroU8)>, Error> {
    use worth_value::Value;
    let mut groups = Vec::new();
    let invalid = Error::Corrupt("approval groups");
    for pair in row.fields()?.chunks(2) {
        let [Value::Entity(group), Value::UInt(count)] = pair else {
            return Err(invalid);
        };
        let Some(count) = u8::try_from(*count).ok().and_then(std::num::NonZeroU8::new) else {
            return Err(invalid);
        };
        if groups.last().is_some_and(|(prior, _)| prior >= group) {
            return Err(invalid);
        }
        groups.push((*group, count));
    }
    if groups.is_empty() {
        return Err(invalid);
    }
    Ok(groups)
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
pub fn fork_plane(
    home: &RowSpace,
    from: BranchId,
    to: BranchId,
) -> Result<Vec<LoggedWrite>, Error> {
    let mut writes = Vec::new();
    for key in [protection_key, approval_groups_key] {
        if let Some(row) = home.get(&key(from))? {
            writes.push(LoggedWrite::authored(key(to), Some(row.cell().clone())));
        }
    }
    Ok(writes)
}

/// The home writes that drop the security plane of `branch`, which is
/// going away. The splice drops its grant roots with its reference.
pub(crate) fn drop_plane(home: &RowSpace, branch: BranchId) -> Result<Vec<LoggedWrite>, Error> {
    let mut writes = Vec::new();
    for key in [protection_key(branch), approval_groups_key(branch)] {
        if home.get(&key)?.is_some() {
            writes.push(LoggedWrite::authored(key, None));
        }
    }
    Ok(writes)
}
