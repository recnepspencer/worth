//! Authorization facts as home rows, read back through
//! [`FactReader`]. Principals, memberships and grants are home rows so one
//! revocation reaches every branch at once; relation facts are the branch's
//! own edges. A transaction reads them through its tracked drafts, so a
//! concurrent revocation conflicts the write that relied on the old grant.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;

use worth_authz::{
    Ability, AbilityId, BranchProtection, FactReader, Grant, GrantEffect, GrantTarget,
    PrincipalStatus, RelationKind, Rights,
};
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::Value;

use super::branch_plane::stored_protection;
use crate::rows::{
    directory_key, out_range, Cell, DirectoryRow, GrantRow, PrincipalRow, RowKey, RowRead, Scope,
    SystemCluster, NO_ITEM, PRESENCE,
};
use crate::Error;

/// Stand-in entity ids for scope and branch grant targets.
const SCOPE_TARGETS: TableId = TableId::new(u32::MAX - 1);
const BRANCH_TARGETS: TableId = TableId::new(u32::MAX - 2);

pub(crate) fn principal_key(principal: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Principals, principal, PRESENCE)
}

/// The home row recording that `principal` spent fresh-auth `nonce`.
pub(crate) fn nonce_key(principal: EntityId, nonce: u64) -> RowKey {
    RowKey::system(
        SystemCluster::SpentNonces,
        principal,
        SchemaAspectId::new(0),
    )
    .with_item(EntityId::new(TableId::new(0), nonce, 0))
}

pub(crate) fn membership_key(member: EntityId, group: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Memberships, member, PRESENCE).with_item(group)
}

/// What an unreadable protection row stands for: every operation guarded.
const FULLY: BranchProtection = BranchProtection::open()
    .forbid_direct_writes()
    .require_distinct_approver()
    .forbid_delete()
    .forbid_merge_as_source()
    .forbid_merge_into()
    .forbid_branch_from();

/// The aspect tag of grants that target one entity.
const ENTITY_TARGET: SchemaAspectId = SchemaAspectId::new(0);

fn target_slot(target: GrantTarget) -> (EntityId, u32) {
    match target {
        GrantTarget::Entity(entity) => (entity, ENTITY_TARGET.get()),
        GrantTarget::Scope(scope) => (EntityId::new(SCOPE_TARGETS, scope.get(), 0), 1),
        GrantTarget::Branch(branch) => (EntityId::new(BRANCH_TARGETS, branch.get(), 0), 2),
    }
}

/// The branch the grant row at `key` targets, when it targets a branch.
pub(crate) fn granted_branch(key: &RowKey) -> Option<BranchId> {
    let slot = key.entity();
    (slot.table() == BRANCH_TARGETS).then(|| BranchId::new(slot.slot()))
}

pub(crate) fn grant_key(target: GrantTarget, grant: EntityId) -> RowKey {
    let (entity, tag) = target_slot(target);
    RowKey::system(SystemCluster::HomeGrants, entity, SchemaAspectId::new(tag)).with_item(grant)
}

fn grants_range(target: GrantTarget) -> std::ops::RangeInclusive<RowKey> {
    grant_key(target, NO_ITEM).items_range()
}

/// A grant's rights as its built-in and custom bit masks.
fn rights_masks(rights: Rights) -> (u64, u64) {
    rights
        .iter()
        .fold((0, 0), |(builtin, custom), ability| match ability {
            Ability::Custom(id) => (builtin, custom | 1 << id.get()),
            builtin_ability @ (Ability::Read
            | Ability::ReadSensitive
            | Ability::Reveal
            | Ability::Write
            | Ability::Merge
            | Ability::Approve) => {
                let bit = Ability::ALL
                    .iter()
                    .position(|a| *a == builtin_ability)
                    .unwrap_or(0);
                (builtin | 1 << bit, custom)
            }
        })
}

fn rights_of(builtin: u64, custom: u64) -> Rights {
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
    }
    .cell()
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
    } = GrantRow::decode(fields)?;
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
    Ok(grant)
}

/// Whether a grant row is a readable allow; any other row may deny.
fn readable_allow(fields: &[Value]) -> bool {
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
        }) => allow,
        Err(_) => false,
    }
}

/// The facts of one branch: home rows `H` and branch rows `B`.
///
/// [`FactReader`] cannot refuse, so a fact that fails to load (or a grant
/// row that fails to decode) answers as if absent and is kept here; every
/// user calls [`Facts::settle`] after its decision and discards the
/// decision when a fact was missing. No answer built on a missing fact
/// leaves this crate.
pub(crate) struct Facts<'a, H: RowRead + ?Sized, B: RowRead + ?Sized> {
    home: &'a H,
    branch: &'a B,
    failure: RefCell<Option<Error>>,
    /// Where grants on single entities may deny, read once.
    row_denies: OnceCell<RowDenies>,
}

impl<'a, H: RowRead + ?Sized, B: RowRead + ?Sized> Facts<'a, H, B> {
    pub(crate) fn new(home: &'a H, branch: &'a B) -> Self {
        Self {
            home,
            branch,
            failure: RefCell::new(None),
            row_denies: OnceCell::new(),
        }
    }

    /// The first fact that failed to load since the last settle.
    pub(crate) fn settle(&self) -> Result<(), Error> {
        self.failure.take().map_or(Ok(()), Err)
    }

    fn noted<T: Default>(&self, read: Result<T, Error>) -> T {
        read.unwrap_or_else(|error| {
            self.failure.borrow_mut().get_or_insert(error);
            T::default()
        })
    }

    /// `branch`'s protection, read from its home row so a concurrent change
    /// conflicts the decision that relied on it; a branch with no row is
    /// protected as `fallback`, what its sharing says. A row that fails to
    /// load or decode protects fully, and is kept for [`Facts::settle`].
    pub(crate) fn protection(
        &self,
        branch: BranchId,
        fallback: BranchProtection,
    ) -> BranchProtection {
        self.noted(stored_protection(self.home, branch, fallback).map(Some))
            .unwrap_or(FULLY)
    }

    /// The partitions whose rows a grant on a single entity may deny. Any
    /// grant row that is not a readable allow counts as a deny. A denied
    /// entity reaches its own partition, and every partition once anything
    /// relates to it, since a related row may inherit the deny; an entity
    /// absent from the branch reaches none. A fact that fails to load
    /// reaches every partition, and is kept for [`Facts::settle`].
    fn row_denies(&self) -> &RowDenies {
        self.row_denies.get_or_init(|| {
            let range = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
            let mut denied = BTreeSet::new();
            let read = self.home.rows(&range, &mut |key, fields| {
                if key.aspect() == ENTITY_TARGET && !readable_allow(fields) {
                    denied.insert(key.entity());
                }
            });
            let mut reach = RowDenies {
                everywhere: read.is_err(),
                scopes: BTreeSet::new(),
            };
            for entity in self.noted(read.map(|()| denied)) {
                match self.deny_reach(entity) {
                    Ok(Reach::Nowhere) => {}
                    Ok(Reach::Partition(scope)) => {
                        reach.scopes.insert(scope);
                    }
                    Ok(Reach::Everywhere) => reach.everywhere = true,
                    Err(error) => {
                        self.failure.borrow_mut().get_or_insert(error);
                        reach.everywhere = true;
                    }
                }
            }
            reach
        })
    }

    fn deny_reach(&self, entity: EntityId) -> Result<Reach, Error> {
        let mut related = false;
        self.branch.rows(
            &RowKey::entity_range(Scope::Branch, SystemCluster::RelationIn.id(), entity),
            &mut |_, _| related = true,
        )?;
        if related {
            return Ok(Reach::Everywhere);
        }
        Ok(match self.branch.row(&directory_key(entity))? {
            Some(cell) => Reach::Partition(DirectoryRow::decode(&cell)?.scope),
            None => Reach::Nowhere,
        })
    }
}

/// Where grants on single entities may deny.
struct RowDenies {
    everywhere: bool,
    scopes: BTreeSet<ScopeKey>,
}

/// Where a deny on one entity reaches.
enum Reach {
    Nowhere,
    Partition(ScopeKey),
    Everywhere,
}

impl<H: RowRead + ?Sized, B: RowRead + ?Sized> FactReader for Facts<'_, H, B> {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus {
        match self
            .noted(self.home.row(&principal_key(principal)))
            .map(|fields| PrincipalRow::decode(&fields))
        {
            Some(Ok(PrincipalRow { active: true })) => PrincipalStatus::Active,
            Some(_) => PrincipalStatus::Suspended,
            None => PrincipalStatus::Unknown,
        }
    }

    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>) {
        let range = membership_key(member, NO_ITEM).items_range();
        self.noted(
            self.home
                .rows(&range, &mut |key, _| groups.push(key.item())),
        );
    }

    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>) {
        self.noted(
            self.branch
                .rows(&out_range(entity, relation.get()), &mut |key, _| {
                    targets.push(key.item())
                }),
        );
    }

    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>) {
        let mut undecodable = Ok(());
        self.noted(
            self.home
                .rows(
                    &grants_range(target),
                    &mut |_, fields| match decode_grant(target, fields) {
                        Ok(grant) => grants.push(grant),
                        Err(error) => undecodable = Err(error),
                    },
                ),
        );
        self.noted(undecodable);
    }

    /// The grant row `id` on `target`.
    fn grant(&self, target: GrantTarget, id: EntityId) -> Option<Grant> {
        let fields = self.noted(self.home.row(&grant_key(target, id)))?;
        self.noted(decode_grant(target, &fields).map(Some))
    }

    /// Whether a grant on a single entity may deny some row of `scope`:
    /// without one, no row is denied apart from its partition, so a
    /// partition-wide decision holds for each of its rows.
    fn scope_has_row_denies(&self, scope: ScopeKey) -> bool {
        let reach = self.row_denies();
        reach.everywhere || reach.scopes.contains(&scope)
    }
}

/// A principal's status row.
pub(crate) fn principal_cell(active: bool) -> Cell {
    PrincipalRow { active }.cell()
}
