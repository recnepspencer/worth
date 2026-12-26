//! How far a change to what authorization reads can carry.

use std::collections::BTreeSet;

use worth_authz::{FactReader, RebacPolicy};
use worth_id::EntityId;

/// Every entity whose rights `touched` may decide under `policy`: the
/// touched ones, each entity that inherits from one through an inheriting
/// relation, transitively, and each linked to one either way through a
/// path rule's relation, transitively; `None` once it would pass the
/// policy's traversal budget.
pub(super) fn affected(
    facts: &impl FactReader,
    policy: &RebacPolicy,
    touched: &[EntityId],
) -> Option<BTreeSet<EntityId>> {
    let mut pathing: Vec<_> = (policy.path_rules().iter())
        .flat_map(|rule| rule.hops().iter().map(|hop| hop.relation()))
        .collect();
    pathing.sort_unstable();
    pathing.dedup();
    let mut affected: BTreeSet<EntityId> = touched.iter().copied().collect();
    let (mut work, mut found) = (touched.to_vec(), Vec::new());
    while let Some(entity) = work.pop() {
        found.clear();
        for &relation in policy.inheriting() {
            facts.relating(entity, relation, &mut found);
        }
        for &relation in &pathing {
            facts.relating(entity, relation, &mut found);
            facts.related(entity, relation, &mut found);
        }
        for &next in &found {
            if affected.insert(next) {
                work.push(next);
            }
        }
        if affected.len() > policy.traversal_budget() {
            return None;
        }
    }
    Some(affected)
}
