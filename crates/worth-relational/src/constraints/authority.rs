//! Authorization facts as home rows, read back through
//! [`FactReader`]. Principals, memberships and grants are home rows so one
//! revocation reaches every branch at once; relation facts are the branch's
//! own edges. A transaction reads them through its tracked drafts, so a
//! concurrent revocation conflicts the write that relied on the old grant.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::{
    BranchProtection, FactReader, FieldRef, Grant, GrantTarget, PrincipalStatus, RelationKind,
};
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::Value;

use super::branch_plane::stored_protection;
use super::grant_rows::{decode_grant, grant_key, grants_range, readable_allow, ENTITY_TARGET};
use crate::rows::{
    aspect_key, directory_key, in_range, out_range, DirectoryRow, PrincipalRow, RowKey, RowRead,
    Scope, StoredCell, SystemCluster, NO_ITEM, PRESENCE,
};
use crate::Error;

pub fn principal_key(principal: EntityId) -> RowKey {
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

pub(crate) fn author_link(principal: EntityId, other: EntityId) -> RowKey {
    RowKey::system(SystemCluster::AuthorLinks, principal, PRESENCE).with_item(other)
}

/// What an unreadable protection row stands for: every operation guarded.
const FULLY: BranchProtection = BranchProtection::open()
    .forbid_direct_writes()
    .require_distinct_approver()
    .forbid_delete()
    .forbid_merge_as_source()
    .forbid_merge_into()
    .forbid_branch_from();

/// Only immutable inputs to a committed read. Tracked drafts never use this.
pub(crate) struct Resolved {
    pub(crate) principal: EntityId,
    pub(crate) status: PrincipalStatus,
    pub(crate) subjects: Arc<BTreeSet<EntityId>>,
    pub(crate) entity_grants: bool,
    pub(crate) edgeless: std::sync::OnceLock<bool>,
}

/// The facts of one branch: home rows `H` and branch rows `B`.
///
/// [`FactReader`] cannot refuse, so a fact that fails to load (or a grant
/// row that fails to decode) answers as if absent and is kept here; every
/// user calls [`Facts::settle`] after its decision and discards the
/// decision when a fact was missing. No answer built on a missing fact
/// leaves this crate.
pub struct Facts<'a, H: RowRead + ?Sized, B: RowRead + ?Sized> {
    home: &'a H,
    branch: &'a B,
    failure: RefCell<Option<Error>>,
    resolved: Option<Arc<Resolved>>,
    /// Where grants on single entities may deny, read once.
    row_denies: OnceCell<RowDenies>,
}

impl<'a, H: RowRead + ?Sized, B: RowRead + ?Sized> Facts<'a, H, B> {
    pub fn new(home: &'a H, branch: &'a B) -> Self {
        Self {
            home,
            branch,
            failure: RefCell::new(None),
            resolved: None,
            row_denies: OnceCell::new(),
        }
    }

    pub(crate) fn with_resolved(mut self, resolved: Arc<Resolved>) -> Self {
        self.resolved = Some(resolved);
        self
    }

    /// The same home's facts read with `branch`'s rows: what another
    /// branch holds, its grants and protections read as these are.
    pub fn with_branch<'b, C: RowRead + ?Sized>(&self, branch: &'b C) -> Facts<'b, H, C>
    where
        'a: 'b,
    {
        Facts::new(self.home, branch)
    }

    /// The home rows these facts read.
    pub(crate) fn home_rows(&self) -> &'a H {
        self.home
    }

    /// The first fact that failed to load since the last settle.
    pub fn settle(&self) -> Result<(), Error> {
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
    pub fn protection(&self, branch: BranchId, fallback: BranchProtection) -> BranchProtection {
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
    fn resolved_subjects(&self, principal: EntityId) -> Option<Arc<BTreeSet<EntityId>>> {
        let resolved = self.resolved.as_ref()?;
        (resolved.principal == principal).then(|| resolved.subjects.clone())
    }

    fn partition_only(&self, inheriting: &[RelationKind]) -> bool {
        let Some(resolved) = &self.resolved else {
            return false;
        };
        !resolved.entity_grants
            && (inheriting.is_empty()
                || *resolved.edgeless.get_or_init(|| {
                    let edges =
                        RowKey::cluster_range(Scope::Branch, SystemCluster::RelationOut.id());
                    self.branch.indexed().is_some_and(|rows| {
                        rows.range_stamp(&edges).is_ok_and(|stamp| stamp.count == 0)
                    })
                }))
    }

    fn principal_status(&self, principal: EntityId) -> PrincipalStatus {
        if let Some(resolved) = &self.resolved
            && resolved.principal == principal
        {
            return resolved.status;
        }
        match self
            .noted(self.home.row(&principal_key(principal)))
            .map(|fields| PrincipalRow::decode(&fields))
        {
            Some(Ok(row)) if row.active() => PrincipalStatus::Active,
            Some(_) => PrincipalStatus::Suspended,
            None => PrincipalStatus::Unknown,
        }
    }

    fn author_links(&self, principal: EntityId, links: &mut Vec<EntityId>) {
        let range = author_link(principal, NO_ITEM).items_range();
        self.noted(self.home.rows(&range, &mut |key, _| links.push(key.item())));
    }

    fn approval_groups(&self, branch: BranchId) -> Vec<(EntityId, std::num::NonZeroU8)> {
        let key = super::branch_plane::approval_groups_key(branch);
        self.noted(self.home.row(&key))
            .map(|row| self.noted(super::branch_plane::decode_approval_groups(&row)))
            .unwrap_or_default()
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

    fn relating(&self, entity: EntityId, relation: RelationKind, sources: &mut Vec<EntityId>) {
        self.noted(
            self.branch
                .rows(&in_range(entity, relation.get()), &mut |key, _| {
                    sources.push(key.item())
                }),
        );
    }

    /// The field of `entity`'s aspect row on the branch, where the entity
    /// is placed; an absent entity, row or field answers `None`.
    fn field(&self, entity: EntityId, field: FieldRef) -> Option<Value> {
        let placement = self.noted(self.branch.row(&directory_key(entity)))?;
        let placement = self.noted(DirectoryRow::decode(&placement).map(Some))?;
        let row = self.noted(
            self.branch
                .row(&aspect_key(placement, entity, field.aspect())),
        )?;
        let index = usize::try_from(field.index()).ok()?;
        // A spilled sibling leaves this field inline; a spilled field loads.
        let slot = row.slot(index)?;
        self.noted(slot.materialize(&self.branch.pages()).map(Some))
    }

    fn branch_vote(
        &self,
        branch: BranchId,
        subjects: &BTreeSet<EntityId>,
        ability: worth_authz::Ability,
        effect: worth_authz::GrantEffect,
        at: worth_value::Timestamp,
        accept: &mut dyn FnMut(&Grant) -> bool,
    ) -> Option<bool> {
        let home = self.home.indexed()?;
        let masks = super::grant_rows::rights_masks(worth_authz::Rights::NONE.with(ability));
        Some(self.noted(home.branch_vote(
            branch,
            subjects,
            masks,
            effect == worth_authz::GrantEffect::Allow,
            at,
            |row| {
                Ok(accept(&decode_grant(
                    GrantTarget::Branch(branch),
                    row.cell(),
                )?))
            },
        )))
    }

    fn grants_for(
        &self,
        target: GrantTarget,
        subjects: &BTreeSet<EntityId>,
        grants: &mut Vec<Grant>,
    ) {
        if let GrantTarget::Branch(branch) = target
            && let Some(home) = self.home.indexed()
        {
            self.noted(home.branch_grants(branch, Some(subjects), |_, row| {
                if let Some(grant) = self.noted(decode_grant(target, row.cell()).map(Some)) {
                    grants.push(grant);
                }
            }));
        } else {
            self.grants_on(target, grants);
        }
    }

    fn disclosure_grants(&self, scopes: &mut Vec<ScopeKey>, grants: &mut Vec<Grant>) -> bool {
        let Some(home) = self.home.indexed() else {
            return false;
        };
        let inventory = RowKey::cluster_range(Scope::Home, SystemCluster::DisclosureScopes.id());
        scopes.push(ScopeKey::new(0));
        self.noted(home.scan(&inventory, |key, _| {
            scopes.push(ScopeKey::new(key.entity().slot()))
        }));
        // Branch grants live in their own partitions and are decided by
        // Access on the requested branch, including inherited fork cuts.
        let global = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
        self.noted(home.scan_while(&global, |key, row| {
            grants.push(super::grant_at(*key, row.cell())?);
            Ok(true)
        }));
        true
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
pub(crate) fn principal_cell(active: bool) -> StoredCell {
    PrincipalRow {
        local: active,
        suspended_by_provider: false,
    }
    .cell()
}
