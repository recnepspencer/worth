//! The complete inherited tally of an entity, memoized per access so rows
//! sharing ancestors expand them once.

use std::collections::BTreeMap;

use worth_id::EntityId;

use super::tally::Tally;
use super::Access;
use crate::facts::GrantTarget;
use crate::Error;

/// For each entity an access has resolved: the tally of every live grant its
/// subjects hold on the entity and on every entity it inherits from.
///
/// Equivalence contract: the identity basis is the entity alone, because the
/// fact snapshot, audience, instant and subjects are fixed for the access's
/// whole life; the comparator is entity equality; nothing invalidates an
/// entry before the access is dropped. Only complete results are stored (a
/// traversal over budget stores nothing and fails again when retried), so a
/// decision never depends on which decisions came before it.
#[derive(Clone, Debug, Default)]
pub(crate) struct InheritedTallies {
    by_entity: BTreeMap<EntityId, Tally>,
}

impl Access<'_> {
    /// The tally over `entity` and everything it inherits from.
    ///
    /// Traversing on demand, the entity's own grants are folded with the
    /// memoized tally of each direct parent, so siblings under one parent
    /// share a single walk of the parent's ancestors. With a maintained
    /// inheritance closure the ancestors are read from it instead.
    pub(super) fn inherited_tally(&self, entity: EntityId) -> Result<Tally, Error> {
        if self.authorizer.inheritance_closure().is_some()
            || self.authorizer.policy().inheriting().is_empty()
        {
            return self.closure_tally(entity);
        }
        if let Some(tally) = self.memoized(entity) {
            return Ok(tally);
        }
        let mut grants = Vec::new();
        let mut parents = Vec::new();
        self.authorizer.parents_of(entity, &mut parents);
        parents.sort_unstable();
        parents.dedup();
        let mut tally = self.target_tally(GrantTarget::Entity(entity), &mut grants);
        for parent in parents {
            tally = tally.union(self.closure_tally(parent)?);
        }
        self.remember(entity, tally);
        Ok(tally)
    }

    /// The tally over `entity` and its whole ancestor set, found by one
    /// bounded traversal (or one closure read) and memoized.
    fn closure_tally(&self, entity: EntityId) -> Result<Tally, Error> {
        if let Some(tally) = self.memoized(entity) {
            return Ok(tally);
        }
        let ancestors = self.authorizer.ancestors_of(entity)?;
        let mut grants = Vec::new();
        let tally =
            std::iter::once(entity)
                .chain(ancestors)
                .fold(Tally::default(), |tally, ancestor| {
                    tally.union(self.target_tally(GrantTarget::Entity(ancestor), &mut grants))
                });
        self.remember(entity, tally);
        Ok(tally)
    }

    fn memoized(&self, entity: EntityId) -> Option<Tally> {
        self.inherited.borrow().by_entity.get(&entity).copied()
    }

    fn remember(&self, entity: EntityId, tally: Tally) {
        self.inherited.borrow_mut().by_entity.insert(entity, tally);
    }
}
