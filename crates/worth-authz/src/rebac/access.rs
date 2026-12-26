//! One audience's resolved subjects, and the decisions made from them.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use worth_id::{BranchId, EntityId, ScopeKey};

use super::abilities::AbilityTable;
use super::inherited::InheritedTallies;
use super::tally::Tally;
use super::{Audience, Authorizer, Decision, DenialReason, PartitionAccess};

mod unrestricted;
use crate::facts::{Ability, Grant, GrantEffect, GrantTarget, Rights, RowRef, Witnessing};
use crate::kernel::{branch_row_share, Mask};
use crate::Error;

/// An audience bound to its subjects: the principal and every group it
/// belongs to. Built by [`Authorizer::access`].
///
/// An access remembers, for each entity it has decided, the grants reaching
/// that entity through inheritance, so many rows under one deep hierarchy
/// expand the shared ancestors once. The memo is exact (the facts, audience
/// and subjects are fixed for the access's life) and is dropped with it.
/// It lives in a `RefCell`, so an access is used from one thread at a time;
/// build one access per thread from a shared [`Authorizer`].
#[derive(Clone)]
pub struct Access<'a> {
    pub(super) authorizer: Authorizer<'a>,
    pub(super) audience: Audience,
    pub(super) subjects: Arc<BTreeSet<EntityId>>,
    pub(super) standing: Standing,
    // A field batch asks about the same row for presence and each aspect,
    // and consecutive rows often share a scope. Both answers are fixed
    // only within this access, including its audience, instant and facts.
    last_row: Cell<Option<(RowRef, Mask)>>,
    // Keep the common one-scope case allocation-free. Interleaved scopes
    // spill into the map once, and grow only with distinct scopes read.
    first_partition: Cell<Option<(ScopeKey, Tally)>>,
    partitions: RefCell<BTreeMap<ScopeKey, Tally>>,
    partition_only: OnceCell<bool>,
    pub(super) inherited: RefCell<InheritedTallies>,
}

/// What the facts said about the audience before any decision.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Standing {
    /// The principal is active; an inactive one holds no rights.
    pub(crate) active: bool,
    /// The reader vouched that no subject holds a live deny anywhere.
    pub(crate) deny_free: bool,
}

impl<'a> Access<'a> {
    pub(crate) fn new(
        authorizer: Authorizer<'a>,
        audience: Audience,
        subjects: Arc<BTreeSet<EntityId>>,
        standing: Standing,
    ) -> Self {
        Self {
            authorizer,
            audience,
            subjects,
            standing,
            last_row: Cell::default(),
            first_partition: Cell::default(),
            partitions: RefCell::default(),
            partition_only: OnceCell::new(),
            inherited: RefCell::default(),
        }
    }

    pub fn audience(&self) -> Audience {
        self.audience
    }

    /// Whether the principal is active; an inactive one holds no rights.
    pub fn is_active(&self) -> bool {
        self.standing.active
    }

    pub(crate) fn member_of(&self, group: EntityId) -> bool {
        group != self.audience.principal() && self.subjects.contains(&group)
    }

    /// The principal and every group it belongs to, ascending.
    pub fn subjects(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.subjects.iter().copied()
    }

    /// Every right the audience holds on `row`: allowed by a live grant on
    /// the row's entity, an entity it inherits from or its scope, or by a
    /// matching path rule, less every right a live deny on any of them or
    /// on the audience's branch takes, every right a matching path rule
    /// denies and every right a conflict-of-interest rule withholds. An
    /// allow on the branch never reaches a row. A row settled from others
    /// has none of its own: [`Disclosure`](crate::Disclosure) answers for it.
    /// This visits every inherited entity; [`decide`](Self::decide) can stop
    /// sooner when only some rights matter.
    pub fn rights_on_row(&self, row: RowRef) -> Result<Rights, Error> {
        Ok(self.table().decode(self.mask_on_row(row)?))
    }

    fn mask_on_row(&self, row: RowRef) -> Result<Mask, Error> {
        if !self.standing.active {
            return Ok(Mask::default());
        }
        if let Some((last, mask)) = self.last_row.get()
            && last == row
        {
            return Ok(mask);
        }
        if self.is_settled(row)? {
            return Ok(Mask::default());
        }
        // Branch entry and governance-only decisions must never probe
        // relation data, even to select a row traversal optimization.
        let partition_only = self.partition_only.get_or_init(|| {
            let policy = self.authorizer.policy();
            policy.path_rules().is_empty()
                && policy.conflict_rules().is_empty()
                // Even an edgeless inheritance walk charges the root.
                && (policy.inheriting().is_empty() || policy.traversal_budget() > 0)
                && self.authorizer.facts().partition_only(policy.inheriting())
        });
        let tally = if *partition_only {
            self.partition_tally(row.scope())
        } else {
            self.row_tally(row)?
        };
        let mask = tally.effective();
        self.last_row.set(Some((row, mask)));
        Ok(mask)
    }

    /// Whether `row` is disclosed by the rows it was settled from.
    fn is_settled(&self, row: RowRef) -> Result<bool, Error> {
        Ok(row.scope() == ScopeKey::WITNESSED
            || self.witnesses(row, &mut Vec::new())? == Witnessing::Every)
    }

    /// [`FactReader::witnesses`](crate::FactReader::witnesses) here.
    pub(crate) fn witnesses(
        &self,
        row: RowRef,
        out: &mut Vec<EntityId>,
    ) -> Result<Witnessing, Error> {
        self.authorizer.facts().witnesses(row, out)
    }

    /// [`FactReader::placement`](crate::FactReader::placement) here.
    pub(crate) fn placement(&self, entity: EntityId) -> Result<Option<ScopeKey>, Error> {
        self.authorizer.facts().placement(entity)
    }

    /// The deciding policy's ability table.
    fn table(&self) -> &'a AbilityTable {
        self.authorizer.policy().table()
    }

    /// The rights grants on `branch` itself give the audience: what it may
    /// do to the branch, never to its rows.
    pub fn rights_on_branch(&self, branch: BranchId) -> Rights {
        if !self.standing.active {
            return Rights::NONE;
        }
        let mask = self.tally(&[GrantTarget::Branch(branch)]).effective();
        self.table().decode(mask)
    }

    /// Whether the audience holds every right in `needed` on `row`, and why
    /// not if it does not. A live deny of any needed right dominates.
    ///
    /// When the reader vouches that no subject holds a live deny
    /// ([`FactReader::subjects_have_any_deny`](crate::FactReader::subjects_have_any_deny)
    /// answered `false`), the row's ancestors are visited breadth-first and
    /// the walk stops at the first one whose allows complete `needed`, so a
    /// grant near the row decides without expanding the rest of the
    /// hierarchy. Otherwise every inherited entity is visited.
    pub fn decide(&self, row: RowRef, needed: Rights) -> Result<Decision, Error> {
        let needed = self.table().need(&needed);
        if !self.standing.active {
            return Ok(Decision::Denied(DenialReason::PrincipalInactive));
        }
        if self.is_settled(row)? {
            return Ok(Decision::Denied(DenialReason::NotGranted));
        }
        if self.standing.deny_free
            && let Some(decision) = self.decide_deny_free(row, needed)?
        {
            return Ok(decision);
        }
        Ok(self.row_tally(row)?.decide(needed))
    }

    /// Whether the audience holds every right in `needed` on `row`.
    pub fn allows(&self, row: RowRef, needed: Rights) -> Result<bool, Error> {
        Ok(self.decide(row, needed)?.is_allowed())
    }

    /// Whether `ability` is allowed on `row`, and why not if it is not.
    pub fn check(&self, ability: Ability, row: RowRef) -> Result<Decision, Error> {
        self.decide(row, Rights::NONE.with(ability))
    }

    /// Whether `ability` is allowed on `branch` itself.
    pub fn check_branch(&self, ability: Ability, branch: BranchId) -> Decision {
        if !self.standing.active {
            return Decision::Denied(DenialReason::PrincipalInactive);
        }
        let target = GrantTarget::Branch(branch);
        let table = self.table();
        let needed = table.need(&Rights::NONE.with(ability));
        for effect in [GrantEffect::Deny, GrantEffect::Allow] {
            let found = self.authorizer.facts().branch_vote(
                branch,
                &self.subjects,
                ability,
                effect,
                self.audience.at(),
                &mut |grant| {
                    grant.effect() == effect && table.holds(self.live_mask(target, grant), ability)
                },
            );
            match found {
                None => return self.tally(&[target]).decide(needed),
                Some(true) => {
                    let voted = Tally::default().with_rights(effect, needed.mask);
                    return voted.decide(needed);
                }
                Some(false) => {}
            }
        }
        Tally::default().decide(needed)
    }

    /// Whether `ability` is allowed on a row of `scope` holding no grant,
    /// edge or path of its own, such as one about to be inserted there:
    /// the grants on the scope less the denies on the audience's branch.
    pub fn check_scope(&self, ability: Ability, scope: ScopeKey) -> Decision {
        if !self.standing.active {
            return Decision::Denied(DenialReason::PrincipalInactive);
        }
        if scope == ScopeKey::WITNESSED {
            return Decision::Denied(DenialReason::NotGranted);
        }
        let needed = self.table().need(&Rights::NONE.with(ability));
        self.partition_tally(scope).decide(needed)
    }

    /// How the rows of `scope` look to the audience when each needs `needs`.
    pub fn partition_access(&self, scope: ScopeKey, needs: Rights) -> PartitionAccess {
        if !self.standing.active {
            return PartitionAccess::Hidden;
        }
        let tally = self.partition_tally(scope);
        let needs = self.table().need(&needs);
        let withholdable = self.authorizer.policy().withholdable();
        if needs.undeclared || !tally.deny.intersect(needs.mask).is_empty() {
            // A partition-wide deny reaches every row of the partition, and
            // no row holds an undeclared ability.
            PartitionAccess::Hidden
        } else if scope != ScopeKey::WITNESSED
            && tally.allow.covers(needs.mask)
            && withholdable.intersect(needs.mask).is_empty()
            && !self.authorizer.facts().scope_has_row_denies(scope)
        {
            // No row deny, conflict rule or path rule can withhold a needed
            // right. Settled rows differ in their witnesses, so their
            // partition is never decided whole.
            PartitionAccess::Whole
        } else {
            PartitionAccess::PerRow
        }
    }

    /// Every live grant reaching `row`: its entity and everything the entity
    /// inherits from, its scope, the denies on the audience's branch, and
    /// every path rule matching it.
    fn row_tally(&self, row: RowRef) -> Result<Tally, Error> {
        let partition = self.partition_tally(row.scope());
        let paths = self.path_tally(row.entity())?;
        let inherited = self
            .inherited_tally(row.entity())?
            .union(partition)
            .union(paths);
        Ok(inherited.with_conflict(self.conflicts_on(row.entity())))
    }

    /// The grants every row of `scope` shares: those on the scope, and the
    /// denies on the audience's branch (its allows open the branch, never
    /// its rows).
    fn partition_tally(&self, scope: ScopeKey) -> Tally {
        if let Some((first, tally)) = self.first_partition.get() {
            if first == scope {
                return tally;
            }
            if let Some(&cached) = self.partitions.borrow().get(&scope) {
                return cached;
            }
        }
        let tally = self
            .tally(&[GrantTarget::Scope(scope)])
            .union(self.branch_row_share());
        if self.first_partition.get().is_none() {
            self.first_partition.set(Some((scope, tally)));
        } else {
            self.partitions.borrow_mut().insert(scope, tally);
        }
        tally
    }

    /// What the grants on the audience's branch contribute to a decision on
    /// one of its rows: their denies only.
    pub(super) fn branch_row_share(&self) -> Tally {
        branch_row_share(self.tally(&[GrantTarget::Branch(self.audience.branch())]))
    }

    /// The rights the policy's conflict-of-interest rules withhold on
    /// `entity`: those of every rule whose relation leads from it straight
    /// to one of the subjects.
    pub(super) fn conflicts_on(&self, entity: EntityId) -> Mask {
        let mut related = Vec::new();
        let mut withheld = Mask::default();
        for (relation, rights) in self.authorizer.policy().conflict_rules() {
            let relation = *relation;
            related.clear();
            self.authorizer
                .facts()
                .related(entity, relation, &mut related);
            if related.iter().any(|target| self.subjects.contains(target)) {
                withheld = withheld.union(self.table().mask(rights));
            }
        }
        withheld
    }

    /// Folds every live grant on `targets` held by one of the subjects.
    pub(super) fn tally(&self, targets: &[GrantTarget]) -> Tally {
        let mut grants = Vec::new();
        targets.iter().fold(Tally::default(), |tally, &target| {
            tally.union(self.target_tally(target, &mut grants))
        })
    }

    /// The live grants on exactly `target` held by one of the subjects, read
    /// through the caller's reusable `grants` buffer.
    pub(super) fn target_tally(&self, target: GrantTarget, grants: &mut Vec<Grant>) -> Tally {
        grants.clear();
        self.authorizer
            .facts()
            .grants_for(target, &self.subjects, grants);
        self.fold_grants(target, grants)
    }

    fn fold_grants(&self, target: GrantTarget, grants: &[Grant]) -> Tally {
        grants.iter().fold(Tally::default(), |tally, grant| {
            tally.with_rights(grant.effect(), self.live_mask(target, grant))
        })
    }

    /// The mask of what `grant` holds on `target` for the audience right
    /// now: nothing unless it is live, open to the audience's purpose and
    /// branch, held by a subject, and its delegation chain stands.
    fn live_mask(&self, target: GrantTarget, grant: &Grant) -> Mask {
        let at = self.audience.at();
        if grant.target() != target
            || !grant.is_live_at(at)
            || !grant.applies_to(self.audience.purpose())
            || !grant.applies_on(self.audience.branch())
            || !self.subjects.contains(&grant.subject())
            || matches!(target,GrantTarget::Branch(branch) if !grant.applies_on(branch))
        {
            return Mask::default();
        }
        if grant.parent_grant().is_none() {
            return self.table().mask(grant.rights_ref());
        }
        (self.authorizer.delegated_rights(grant, at))
            .map_or(Mask::default(), |rights| self.table().mask(&rights))
    }
}

impl fmt::Debug for Access<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Access")
            .field("audience", &self.audience)
            .field("subjects", &self.subjects)
            .field("active", &self.standing.active)
            .field("deny_free", &self.standing.deny_free)
            .finish_non_exhaustive()
    }
}
