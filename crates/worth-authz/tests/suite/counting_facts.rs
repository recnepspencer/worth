//! A fact reader that counts what a decision reads: each entity's relation
//! expansions, each target's grant reads and every membership read. It
//! serves a `FactWorld` and answers the deny voucher as each test chooses.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{
    Error, FactReader, FieldRef, Grant, GrantEffect, GrantTarget, PrincipalStatus, RelationKind,
    RowRef, Witnessing,
};
use worth_id::{EntityId, ScopeKey};
use worth_value::{Timestamp, Value};

use super::world::FactWorld;

/// How the reader answers `subjects_have_any_deny`.
#[derive(Clone, Copy, Debug)]
pub enum Voucher {
    /// The trait's fail-closed default: denies may exist.
    Unknown,
    /// The truth, read from the world's grants.
    Honest,
    /// A fixed answer, right or wrong.
    Claim(bool),
}

pub struct CountingFacts<'w> {
    world: &'w FactWorld,
    voucher: Voucher,
    expansions: RefCell<BTreeMap<EntityId, usize>>,
    grant_reads: RefCell<BTreeMap<GrantTarget, usize>>,
    membership_reads: Cell<usize>,
}

impl<'w> CountingFacts<'w> {
    pub fn new(world: &'w FactWorld, voucher: Voucher) -> Self {
        Self {
            world,
            voucher,
            expansions: RefCell::default(),
            grant_reads: RefCell::default(),
            membership_reads: Cell::new(0),
        }
    }

    /// How many times `entity`'s inheriting relations were read.
    pub fn expansions_of(&self, entity: EntityId) -> usize {
        self.expansions.borrow().get(&entity).copied().unwrap_or(0)
    }

    /// Distinct entities whose relations were read, and the total reads.
    pub fn expansions(&self) -> (usize, usize) {
        let expansions = self.expansions.borrow();
        (expansions.len(), expansions.values().sum())
    }

    pub fn grant_reads_of(&self, target: GrantTarget) -> usize {
        self.grant_reads.borrow().get(&target).copied().unwrap_or(0)
    }

    pub fn membership_reads(&self) -> usize {
        self.membership_reads.get()
    }
}

impl FactReader for CountingFacts<'_> {
    fn principal_status(&self, principal: EntityId) -> PrincipalStatus {
        self.world.principal_status(principal)
    }

    fn witnesses(&self, row: RowRef, out: &mut Vec<EntityId>) -> Result<Witnessing, Error> {
        self.world.witnesses(row, out)
    }

    fn placement(&self, entity: EntityId) -> Result<Option<ScopeKey>, Error> {
        self.world.placement(entity)
    }

    fn groups_of(&self, member: EntityId, groups: &mut Vec<EntityId>) {
        self.membership_reads.set(self.membership_reads.get() + 1);
        self.world.groups_of(member, groups);
    }

    fn related(&self, entity: EntityId, relation: RelationKind, targets: &mut Vec<EntityId>) {
        *self.expansions.borrow_mut().entry(entity).or_default() += 1;
        self.world.related(entity, relation, targets);
    }

    fn relating(&self, entity: EntityId, relation: RelationKind, sources: &mut Vec<EntityId>) {
        self.world.relating(entity, relation, sources);
    }

    fn field(&self, entity: EntityId, field: FieldRef) -> Option<Value> {
        self.world.field(entity, field)
    }

    fn disclosure_grants(&self, scopes: &mut Vec<ScopeKey>, grants: &mut Vec<Grant>) -> bool {
        grants.extend(
            self.world
                .grants
                .iter()
                .filter(|g| !matches!(g.target(), GrantTarget::Branch(_))),
        );
        grants.sort_by_key(Grant::target);
        scopes.extend(grants.iter().filter_map(|g| match g.target() {
            GrantTarget::Scope(scope) => Some(scope),
            GrantTarget::Entity(_) | GrantTarget::Branch(_) => None,
        }));
        scopes.dedup();
        true
    }

    fn grants_on(&self, target: GrantTarget, grants: &mut Vec<Grant>) {
        *self.grant_reads.borrow_mut().entry(target).or_default() += 1;
        self.world.grants_on(target, grants);
    }

    fn grant(&self, target: GrantTarget, id: EntityId) -> Option<Grant> {
        self.world.grant(target, id)
    }

    fn partition_only(&self, inheriting: &[RelationKind]) -> bool {
        matches!(self.voucher, Voucher::Honest)
            && !self
                .world
                .grants
                .iter()
                .any(|g| matches!(g.target(), GrantTarget::Entity(_)))
            && !self
                .world
                .relations
                .iter()
                .any(|(_, kind, _)| inheriting.contains(kind))
    }

    fn scope_has_row_denies(&self, scope: ScopeKey) -> bool {
        self.world.scope_has_row_denies(scope)
    }

    fn subjects_have_any_deny(&self, subjects: &BTreeSet<EntityId>, at: Timestamp) -> bool {
        match self.voucher {
            Voucher::Unknown => true,
            Voucher::Claim(answer) => answer,
            Voucher::Honest => self.world.grants.iter().any(|grant| {
                grant.effect() == GrantEffect::Deny
                    && grant.is_live_at(at)
                    && subjects.contains(&grant.subject())
            }),
        }
    }
}
