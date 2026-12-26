//! Incremental disclosure-impact closure for snapshot row and edge diffs.
//!
//! When two views share identical home-tier authority (grants, memberships,
//! delegations, window boundaries and branch protection) and share the same
//! head fence (or are both at their own heads), an unchanged row or edge can
//! change visibility only if its entity, or an entity it inherits from or
//! traverses through a policy path rule, was touched by the structural diff.

use std::collections::{BTreeSet, VecDeque};

use worth_authz::{HopDirection, RebacPolicy, RelationKind};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::posture::home_authority_digest;
use super::ReadView;
use crate::rows::{
    all_edges, aspect_key, directory_key, in_range, out_range, Edge, RowDiffed, RowKey, RowSpace,
    Scope, SystemCluster,
};
use crate::Error;

/// Cap incremental reverse propagation so an adversarial fan-in falls back
/// cleanly to the full cluster scan rather than doing more work than it.
pub(super) fn cap_for((old, new): (&RowSpace, &RowSpace)) -> usize {
    (old.entries().max(new.entries()) / 4).max(256)
}

/// Entities whose disclosure could possibly differ between `from` and `self`,
/// computed from the structural diff `rows`. Returns `None` when the views
/// cannot be compared incrementally (different home-tier authority, different
/// head fences on historical views, or propagation exceeded its cap).
pub(super) fn affected_entities(
    view: &ReadView,
    from: &ReadView,
    rows: &[RowDiffed],
    same_filter: bool,
) -> Result<Option<BTreeSet<EntityId>>, Error> {
    if same_filter {
        let moved = rows.iter().filter(|row| {
            let sides = row.before.as_ref().zip(row.after.as_ref());
            row.key == directory_key(row.key.entity())
                && sides.is_some_and(|(a, b)| a.cell() != b.cell())
        });
        return Ok(Some(moved.map(|row| row.key.entity()).collect()));
    }
    if !incremental_eligible(view, from)? {
        return Ok(None);
    }
    let keys = rows.iter().map(|row| &row.key);
    let sides = (from.rows(), view.rows());
    reached(view.schema.policy(), sides, keys, cap_for(sides))
}

/// Entities whose disclosure the change of `keys` between two row spaces
/// could decide, or `None` once more than `cap` of them could. A conflict
/// rule withholds rights only where its relation starts, so its other end is
/// not reached; an inheriting or path relation is followed from either end
/// its rule reads it by, on both sides.
pub fn reached<'k>(
    policy: &RebacPolicy,
    (old, new): (&RowSpace, &RowSpace),
    keys: impl IntoIterator<Item = &'k RowKey>,
    cap: usize,
) -> Result<Option<BTreeSet<EntityId>>, Error> {
    let mut affected = BTreeSet::new();
    let mut inherit_seeds = Vec::new();
    let mut changed_edges = Vec::new();
    let mut changed_aspects = Vec::new();

    for key in keys {
        if *key == directory_key(key.entity()) {
            let entity = key.entity();
            if affected.insert(entity) && affected.len() > cap {
                return Ok(None);
            }
            if !policy.path_rules().is_empty() {
                changed_aspects.push((entity, None));
            }
        } else if let Some(edge) = Edge::from_out_row(key) {
            // Do not skip record-reference edges here: authorization reads the
            // same edge index, so any relation kind referenced by the policy
            // must propagate. Public EdgeDiff filtering happens separately.
            let kind = RelationKind::new(edge.kind);
            if policy.inheriting().binary_search(&kind).is_ok() {
                inherit_seeds.push(edge.from);
            }
            if policy
                .conflict_rules()
                .binary_search_by_key(&kind, |&(r, _)| r)
                .is_ok()
                && affected.insert(edge.from)
                && affected.len() > cap
            {
                return Ok(None);
            }
            if policy
                .path_rules()
                .iter()
                .any(|rule| rule.hops().iter().any(|hop| hop.relation() == kind))
            {
                changed_edges.push((kind, edge.from, edge.to));
            }
        } else if key.bundled() && !policy.path_rules().is_empty() {
            let aspect = key.aspect();
            if policy.deciding_aspects().binary_search(&aspect).is_ok() {
                changed_aspects.push((key.entity(), Some(aspect)));
            }
        }
    }

    if !propagate_inheritance(policy, (old, new), inherit_seeds, &mut affected, cap)? {
        return Ok(None);
    }
    if !propagate_paths(
        policy,
        (old, new),
        &changed_edges,
        &changed_aspects,
        &mut affected,
        cap,
    )? {
        return Ok(None);
    }
    Ok(Some(affected))
}

/// Whether two views have identical home-tier authority, compatible head
/// fences, and a proven upper bound showing no entity in either snapshot can
/// exceed the policy's traversal budget — so incremental diffing is
/// observationally identical to full-scan disclosure on both answers and
/// refusals (S8).
pub(super) fn incremental_eligible(view: &ReadView, from: &ReadView) -> Result<bool, Error> {
    if !view.fenced_alike(from) || !traversal_cannot_exceed_budget(view, from)? {
        return Ok(false);
    }
    let same_branch = view.branch == from.branch;
    let ours = home_authority_digest(&view.root, view.audience, same_branch)?;
    let theirs = home_authority_digest(&from.root, from.audience, same_branch)?;
    Ok(ours == theirs)
}

/// Proves via O(log N) tree counts and schema structure that neither snapshot
/// contains any entity whose ReBAC inheritance or path-rule walk can exceed
/// `policy.traversal_budget()`. When this cannot be proven, incremental diffing
/// declines so full-scan and incremental paths never diverge on
/// `TraversalBudgetExceeded` across hidden-only graph changes (S8).
fn traversal_cannot_exceed_budget(view: &ReadView, from: &ReadView) -> Result<bool, Error> {
    let policy = view.schema.policy();
    let has_inherit = !policy.inheriting().is_empty();
    let has_paths = !policy.path_rules().is_empty();
    if !has_inherit && !has_paths {
        return Ok(true);
    }
    let budget = policy.traversal_budget();
    if budget == 0 {
        return Ok(false);
    }
    let co_disclosed_only = has_inherit
        && policy.inheriting().iter().all(|kind| {
            view.schema.relation(kind.get()).is_ok_and(|decl| {
                view.schema
                    .classes()
                    .child(decl.from())
                    .is_some_and(|c| c.via == kind.get())
            })
        });
    if co_disclosed_only && !has_paths {
        return Ok(budget >= 2);
    }
    let range = RowKey::cluster_range(Scope::Branch, SystemCluster::RelationOut.id());
    let mut edges = from.rows().range_stamp(&range)?.count;
    edges = edges.max(view.rows().range_stamp(&range)?.count);
    if !from.at_head() {
        edges = edges.max(from.head.snapshot.rows.range_stamp(&range)?.count);
    } else if !view.at_head() {
        edges = edges.max(view.head.snapshot.rows.range_stamp(&range)?.count);
    }
    let Ok(max_edges) = usize::try_from(edges) else {
        return Ok(false);
    };
    if has_inherit {
        let bound = if co_disclosed_only {
            Some(2)
        } else {
            max_edges.checked_add(1)
        };
        if !bound.is_some_and(|n| n <= budget) {
            return Ok(false);
        }
    }
    for rule in policy.path_rules() {
        let hops = rule.hops().len();
        if hops == 0 {
            continue;
        }
        let bound = hops.checked_mul(max_edges).and_then(|n| n.checked_add(1));
        if !bound.is_some_and(|n| n <= budget) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Reverse BFS along `policy.inheriting()` edges in both `old` and `new`:
/// every entity that inherits from a seeded entity via `child --R--> parent`
/// is added to `affected`.
fn propagate_inheritance(
    policy: &RebacPolicy,
    (old, new): (&RowSpace, &RowSpace),
    seeds: Vec<EntityId>,
    affected: &mut BTreeSet<EntityId>,
    cap: usize,
) -> Result<bool, Error> {
    let inheriting = policy.inheriting();
    if seeds.is_empty() || inheriting.is_empty() {
        return Ok(true);
    }
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    for seed in seeds {
        if visited.insert(seed) {
            queue.push_back(seed);
            if affected.insert(seed) && affected.len() > cap {
                return Ok(false);
            }
        }
    }
    while let Some(target) = queue.pop_front() {
        for &relation in inheriting {
            let range = in_range(target, relation.get());
            for rows in [old, new] {
                rows.scan(&range, |key, _| {
                    let child = key.item();
                    if visited.insert(child) {
                        queue.push_back(child);
                    }
                })?;
            }
        }
        if visited.len() > cap {
            return Ok(false);
        }
    }
    affected.extend(visited);
    Ok(affected.len() <= cap)
}

/// Reverse propagation along each `PathRule` for changed edges and changed
/// deciding predicate aspects.
fn propagate_paths(
    policy: &RebacPolicy,
    (old, new): (&RowSpace, &RowSpace),
    changed_edges: &[(RelationKind, EntityId, EntityId)],
    changed_aspects: &[(EntityId, Option<SchemaAspectId>)],
    affected: &mut BTreeSet<EntityId>,
    cap: usize,
) -> Result<bool, Error> {
    if policy.path_rules().is_empty() {
        return Ok(true);
    }
    for rule in policy.path_rules() {
        let hops = rule.hops();
        for (step, hop) in hops.iter().enumerate() {
            let mut frontier = BTreeSet::new();
            for &(kind, from, to) in changed_edges {
                if kind == hop.relation() {
                    let source = match hop.direction() {
                        HopDirection::Out => from,
                        HopDirection::In => to,
                    };
                    frontier.insert(source);
                }
            }
            if !walk_back(hops, step, frontier, (old, new), affected, cap)? {
                return Ok(false);
            }
            if let Some(predicate) = hop.predicate() {
                let target_aspect = predicate.field().aspect();
                let mut pred_frontier = BTreeSet::new();
                for &(entity, aspect) in changed_aspects {
                    if aspect.is_none_or(|a| a == target_aspect) {
                        pred_frontier.insert(entity);
                    }
                }
                if !walk_back(hops, step + 1, pred_frontier, (old, new), affected, cap)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// Walks `frontier` backwards through `hops[..depth]` in both `old` and `new`
/// and inserts every entity reached at step 0 into `affected`.
fn walk_back(
    hops: &[worth_authz::Hop],
    depth: usize,
    mut frontier: BTreeSet<EntityId>,
    (old, new): (&RowSpace, &RowSpace),
    affected: &mut BTreeSet<EntityId>,
    cap: usize,
) -> Result<bool, Error> {
    if frontier.is_empty() {
        return Ok(true);
    }
    for hop in hops.iter().take(depth).rev() {
        let mut prev = BTreeSet::new();
        for &node in &frontier {
            let range = match hop.direction() {
                HopDirection::Out => in_range(node, hop.relation().get()),
                HopDirection::In => out_range(node, hop.relation().get()),
            };
            for rows in [old, new] {
                rows.scan(&range, |key, _| {
                    prev.insert(key.item());
                })?;
            }
            if prev.len() > cap {
                return Ok(false);
            }
        }
        frontier = prev;
        if frontier.is_empty() {
            return Ok(true);
        }
    }
    affected.extend(frontier);
    Ok(affected.len() <= cap)
}

/// Collects every edge incident to any entity in `entities`, plus any
/// identified edge whose owning row is in `entities`, across `old` and `new`.
pub(super) fn incident_edges(
    view: &ReadView,
    (old, new): (&RowSpace, &RowSpace),
    entities: &BTreeSet<EntityId>,
    edges: &mut BTreeSet<Edge>,
) -> Result<(), Error> {
    let identified: Vec<(u32, SchemaAspectId)> = view
        .schema
        .relations()
        .filter_map(|decl| decl.identified().map(|aspect| (decl.kind(), aspect)))
        .collect();
    for &entity in entities {
        for range in all_edges(entity) {
            for rows in [old, new] {
                rows.scan(&range, |key, _| {
                    edges.extend(Edge::from_row(key));
                })?;
            }
        }
        if !identified.is_empty() {
            for rows in [old, new] {
                let Some(at) = rows.placement(entity)? else {
                    continue;
                };
                for &(kind, aspect) in &identified {
                    if let Some(atom) = rows.get(&aspect_key(at, entity, aspect))?
                        && let Some([Value::Entity(from), Value::Entity(to)]) = atom.cell().inline()
                    {
                        edges.insert(Edge {
                            kind,
                            from: *from,
                            to: *to,
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

/// Inserts every aspect key of every entity in `entities` that satisfies
/// `include` across `old` and `new`.
pub(super) fn entity_aspects(
    (old, new): (&RowSpace, &RowSpace),
    entities: &BTreeSet<EntityId>,
    include: impl Fn(&RowKey) -> bool,
    aspects: &mut BTreeSet<(EntityId, SchemaAspectId)>,
) -> Result<(), Error> {
    for &entity in entities {
        for rows in [old, new] {
            if let Some(at) = rows.placement(entity)? {
                let range = RowKey::entity_range(crate::rows::Scope::Branch, at.cluster, entity);
                rows.scan(&range, |key, _| {
                    if include(key) {
                        aspects.insert((key.entity(), key.aspect()));
                    }
                })?;
            }
        }
    }
    Ok(())
}
