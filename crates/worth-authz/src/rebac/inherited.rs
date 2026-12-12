//! The complete inherited tally of an entity. Each access memoizes the closure
//! tally of every ancestor it resolves, with that traversal's cost, so rows
//! sharing a parent walk the parent's ancestors once and still fail exactly
//! when a fresh traversal from the row would.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::EntityId;

use super::tally::Tally;
use super::Access;
use crate::facts::GrantTarget;
use crate::kernel::{charge, charge_root};
use crate::Error;

/// For each ancestor an access has resolved: the tally of every live grant its
/// subjects hold on the ancestor and on everything it inherits from, with the
/// upper bound on the number of entities a traversal from it expands.
///
/// Equivalence contract: the identity basis is the entity alone, because the
/// fact snapshot, audience, instant, subjects and budget are fixed for the
/// access's whole life; the comparator is entity equality; nothing
/// invalidates an entry before the access is dropped. Only ancestors are
/// stored, so the memo grows with the hierarchy's interior rather than the rows
/// decided. Only complete traversals are stored, and a row's tally is composed
/// from its parents' entries only when their summed costs prove a fresh
/// traversal from the row stays within budget; otherwise the row is traversed
/// fresh. A decision therefore equals a fresh access's and never depends on
/// which decisions came before it.
#[derive(Clone, Debug, Default)]
pub(super) struct InheritedTallies {
    // Small shared hierarchies stay in a bounded lookup. Larger ones spill
    // into the ordered map without evicting completed work.
    common: Vec<(EntityId, (Tally, usize))>,
    other: BTreeMap<EntityId, (Tally, usize)>,
    parents: Vec<EntityId>,
}

impl InheritedTallies {
    fn get(&self, entity: EntityId) -> Option<(Tally, usize)> {
        self.common
            .iter()
            .find(|(id, _)| *id == entity)
            .map(|(_, value)| *value)
            .or_else(|| self.other.get(&entity).copied())
    }

    fn remember(&mut self, entity: EntityId, closure: (Tally, usize)) {
        if self.common.len() < 8 {
            self.common.push((entity, closure));
        } else {
            self.other.insert(entity, closure);
        }
    }
}

impl Access<'_> {
    /// The tally over `entity` and everything it inherits from.
    ///
    /// Traversing on demand, the entity's own grants are folded with the
    /// memoized closure tally of each direct parent. A fresh traversal from
    /// the entity expands it once and at most each parent's whole closure, so
    /// when `1 + Σ parent cost` fits the budget the composed tally is exactly
    /// the fresh one; when it does not (the hierarchy is too large, or shared
    /// diamonds and cycles were counted twice) the entity is traversed fresh
    /// under the budget. Every charge is the verified exact-integer `charge`,
    /// whose outcome does not depend on the parents' order; each parent's
    /// closure costs at least one, so charging the parent count first refuses
    /// no composition that would fit. With a maintained inheritance closure
    /// the ancestors are read from it instead, and no budget applies.
    pub(super) fn inherited_tally(&self, entity: EntityId) -> Result<Tally, Error> {
        if self.authorizer.inheritance_closure().is_some() {
            return Ok(self.fresh_closure(entity)?.0);
        }
        let mut grants = Vec::new();
        if self.authorizer.policy().inheriting().is_empty() {
            return Ok(self.target_tally(GrantTarget::Entity(entity), &mut grants));
        }
        let budget = self.authorizer.policy().traversal_budget();
        let Some(root) = charge_root(budget) else {
            return Err(Error::TraversalBudgetExceeded { budget });
        };
        let mut parents = std::mem::take(&mut self.inherited.borrow_mut().parents);
        self.authorizer.parents_of(entity, &mut parents);
        parents.sort_unstable();
        parents.dedup();
        if charge(budget, root, parents.len()).is_none() {
            return Ok(self.fresh_closure(entity)?.0);
        }
        let mut charged = root;
        let mut tally = Tally::default();
        for &parent in &parents {
            let (inherited, cost) = self.closure_tally(parent)?;
            let Some(next) = charge(budget, charged, cost) else {
                return Ok(self.fresh_closure(entity)?.0);
            };
            charged = next;
            tally = tally.union(inherited);
        }
        parents.clear();
        self.inherited.borrow_mut().parents = parents;
        Ok(tally.union(self.target_tally(GrantTarget::Entity(entity), &mut grants)))
    }

    /// The memoized closure tally of the ancestor `entity`, with its cost.
    fn closure_tally(&self, entity: EntityId) -> Result<(Tally, usize), Error> {
        if let Some(found) = self.inherited.borrow().get(entity) {
            return Ok(found);
        }
        // Walk a single-parent chain iteratively. A completed suffix is
        // independent of the child. At a fork, cycle or uncertain charge,
        // use the original bounded walk from the requested ancestor.
        let budget = self.authorizer.policy().traversal_budget();
        let mut path = Vec::new();
        let mut seen = BTreeSet::new();
        let mut parents = Vec::new();
        let mut current = entity;
        let suffix = loop {
            if let Some(found) = self.inherited.borrow().get(current) {
                break Some(found);
            }
            if path.len() == budget || !seen.insert(current) {
                break None;
            }
            path.push(current);
            parents.clear();
            self.authorizer.parents_of(current, &mut parents);
            match parents.as_slice() {
                [] => break Some((Tally::default(), 0)),
                [parent] => current = *parent,
                _ => break None,
            }
        };
        let Some((mut tally, mut cost)) =
            suffix.filter(|(_, cost)| charge(budget, path.len(), *cost).is_some())
        else {
            let closure = self.fresh_closure(entity)?;
            self.inherited.borrow_mut().remember(entity, closure);
            return Ok(closure);
        };
        let mut grants = Vec::new();
        for ancestor in path.into_iter().rev() {
            tally = tally.union(self.target_tally(GrantTarget::Entity(ancestor), &mut grants));
            cost += 1;
            self.inherited
                .borrow_mut()
                .remember(ancestor, (tally, cost));
        }
        Ok((tally, cost))
    }

    /// The tally over `entity` and every entity it inherits from, by one
    /// traversal, with the number of entities that traversal expanded: the
    /// entity itself and each entity reached from it once.
    fn fresh_closure(&self, entity: EntityId) -> Result<(Tally, usize), Error> {
        let mut covered = self.authorizer.ancestors_of(entity)?;
        let expanded = 1 + covered.len();
        covered.insert(entity);
        let mut grants = Vec::new();
        let tally = covered.into_iter().fold(Tally::default(), |tally, target| {
            tally.union(self.target_tally(GrantTarget::Entity(target), &mut grants))
        });
        Ok((tally, expanded))
    }
}
