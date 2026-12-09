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
use worth_value::{Timestamp, Value};

use super::branch_plane::{protection_key, protection_of};
use super::graph::{directory_key, out_range, Placement};
use crate::git::Sharing;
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

/// A grant's rights as its built-in and custom bit masks.
fn rights_masks(rights: Rights) -> (u64, u64) {
    rights
        .iter()
        .fold((0, 0), |(builtin, custom), ability| match ability {
            Ability::Custom(id) => (builtin, custom | 1 << id.get()),
            builtin_ability => {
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

fn instant(at: Option<Timestamp>) -> Value {
    at.map_or(Value::Bool(false), Value::Timestamp)
}

/// A grant row: id, subject, built-in rights, allow, expiry, custom
/// rights, start, parent grant and delegability.
pub(crate) fn grant_cell(grant: &Grant) -> Cell {
    let (builtin, custom) = rights_masks(grant.rights());
    cell(vec![
        Value::Entity(grant.id()),
        Value::Entity(grant.subject()),
        Value::UInt(builtin),
        Value::Bool(grant.effect() == GrantEffect::Allow),
        instant(grant.expires_at()),
        Value::UInt(custom),
        instant(grant.valid_from()),
        grant
            .parent_grant()
            .map_or(Value::Bool(false), Value::Entity),
        Value::Bool(grant.is_delegable()),
    ])
}

pub(crate) fn decode_grant(target: GrantTarget, fields: &[Value]) -> Result<Grant, Error> {
    let [Value::Entity(id), Value::Entity(subject), Value::UInt(builtin), Value::Bool(allow), expiry, Value::UInt(custom), start, parent, Value::Bool(delegable)] =
        fields
    else {
        return Err(Error::Corrupt("grant row"));
    };
    let rights = rights_of(*builtin, *custom);
    let mut grant = if *allow {
        Grant::allow(*id, *subject, rights, target)
    } else {
        Grant::deny(*id, *subject, rights, target)
    };
    if let Value::Timestamp(at) = expiry {
        grant = grant.expiring_at(*at);
    }
    if let Value::Timestamp(at) = start {
        grant = grant.starting_at(*at);
    }
    if let Value::Entity(parent) = parent {
        grant = grant.delegated_from(*parent);
    }
    if *delegable {
        grant = grant.delegable();
    }
    Ok(grant)
}

/// The index row recording that grant `grant` lies under `target`, so a
/// delegated grant's parent is found by id.
pub(crate) fn grant_id_key(grant: EntityId, target: GrantTarget) -> RowKey {
    let (entity, tag) = target_slot(target);
    RowKey::system(
        Scope::Home,
        SystemCluster::GrantIds,
        grant,
        SchemaAspectId::new(tag),
    )
    .with_item(entity)
}

/// The target a grant-id index row records.
fn target_of(key: &RowKey) -> Option<GrantTarget> {
    let entity = key.item();
    match key.aspect().get() {
        0 => Some(GrantTarget::Entity(entity)),
        1 => Some(GrantTarget::Scope(ScopeKey::new(entity.slot()))),
        2 => Some(GrantTarget::Branch(BranchId::new(entity.slot()))),
        _ => None,
    }
}

/// The writes that put `grant` (its row and its id index row).
pub(crate) fn grant_writes(grant: &Grant) -> [(RowKey, Option<Cell>); 2] {
    [
        (
            grant_key(grant.target(), grant.id()),
            Some(grant_cell(grant)),
        ),
        (
            grant_id_key(grant.id(), grant.target()),
            Some(cell(Vec::new())),
        ),
    ]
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
    /// protected as `sharing` says. An undecodable row protects fully.
    pub(crate) fn protection(&self, branch: BranchId, sharing: Sharing) -> BranchProtection {
        match self.noted(self.home.row(&protection_key(branch))) {
            Some(fields) => self
                .noted(protection_of(&fields).map(Some))
                .unwrap_or(FULLY),
            None => match sharing {
                Sharing::Private => BranchProtection::open(),
                Sharing::Shared(protection) => protection,
            },
        }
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
                if key.aspect() == ENTITY_TARGET && fields.get(3) != Some(&Value::Bool(true)) {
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
            Some(cell) => Reach::Partition(Placement::decode(&cell)?.scope),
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
            .as_deref()
        {
            Some([Value::Bool(true)]) => PrincipalStatus::Active,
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

    /// The grant row `id`, through its id index. A forked branch grant
    /// shares its id with the row it was copied from; an id under more
    /// than one target answers `None`, which grants nothing delegated from
    /// it — the safe side.
    fn grant(&self, id: EntityId) -> Option<Grant> {
        let range = grant_id_key(id, GrantTarget::Entity(NO_ITEM)).with_item(NO_ITEM)
            ..=RowKey::system(
                Scope::Home,
                SystemCluster::GrantIds,
                id,
                SchemaAspectId::new(u32::MAX),
            )
            .with_item(EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX));
        let mut targets = Vec::new();
        self.noted(
            self.home
                .rows(&range, &mut |key, _| targets.extend(target_of(key))),
        );
        let [target] = targets[..] else {
            return None;
        };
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
    cell(vec![Value::Bool(active)])
}
