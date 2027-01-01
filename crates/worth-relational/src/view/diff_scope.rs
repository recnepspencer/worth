//! Incremental disclosure-impact closure for snapshot row and edge diffs.
//!
//! When two views share identical home-tier authority (grants, memberships,
//! delegations, window boundaries and branch protection) and share the same
//! head fence (or are both at their own heads), an unchanged row or edge can
//! change visibility only if its entity, or an entity it inherits from or
//! traverses through a policy path rule, was touched by the structural diff.

use std::collections::BTreeSet;

use worth_authz::{HopDirection, RebacPolicy, RelationKind};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::posture::home_authority_digest;
use super::ReadView;
use crate::rows::{
    all_edges, aspect_key, directory_key, Edge, RowKey, RowSpace, Scope, SystemCluster,
};
use crate::schema::EdgeDirection;
use crate::walks::{breadth_first, Adjacency, Route, WalkLimit};
use crate::Error;

/// Cap incremental reverse propagation so an adversarial fan-in falls back
/// cleanly to the full cluster scan rather than doing more work than it.
pub(super) fn cap_for((old, new): (&RowSpace, &RowSpace)) -> usize {
    (old.entries().max(new.entries()) / 4).max(256)
}

/// Row and edge disclosure share the same structural change visitor.
/// For equal filters emit keys immediately. A changed policy needs the
/// keys together to bound reach before incremental disclosure can start.
pub(super) fn structural_changes(
    view: &ReadView,
    from: &ReadView,
    mut each: impl FnMut(RowKey) -> Result<(), Error>,
) -> Result<Option<BTreeSet<EntityId>>, Error> {
    let same = view.same_filter(from)?;
    if !same && !incremental_eligible(view, from)? {
        return Ok(None);
    }
    let sides = (from.rows(), view.rows());
    let mut keys = Vec::new();
    let mut moved = BTreeSet::new();
    let entered = sides.0.diff(sides.1, |row| {
        if !same {
            keys.push(row.key);
            return Ok(());
        }
        if row.key == directory_key(row.key.entity())
            && let (Some(a), Some(b)) = (row.before, row.after)
            && a.cell() != &b
        {
            moved.insert(row.key.entity());
        }
        each(row.key)
    })?;
    view.note_entered(entered);
    if same {
        return Ok(Some(moved));
    }
    let affected = reached(view.schema.policy(), sides, &keys, cap_for(sides))?;
    if affected.is_some() {
        keys.into_iter().try_for_each(each)?;
    }
    Ok(affected)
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

struct PairAdjacency<'a>(&'a RowSpace, &'a RowSpace);

impl Adjacency for PairAdjacency<'_> {
    type Fault = Error;
    fn scan(
        &mut self,
        range: &std::ops::RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        self.0.scan(range, |key, _| each(key.item()))?;
        self.1.scan(range, |key, _| each(key.item()))
    }
    fn admits(&mut self, _: EntityId) -> Result<bool, Error> {
        Ok(true)
    }
}

/// Reverse BFS along `policy.inheriting()` edges in both `old` and `new`.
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
    let hops: Vec<_> = inheriting
        .iter()
        .map(|r| (r.get(), EdgeDirection::In))
        .collect();
    let walked = breadth_first(
        &mut PairAdjacency(old, new),
        Route::Union(&hops),
        &seeds,
        (WalkLimit::new(usize::MAX, cap), None),
    )?;
    if walked.truncated() {
        return Ok(false);
    }
    affected.extend(walked.steps().iter().map(|&(_, id)| id));
    Ok(affected.len() <= cap)
}

/// Reverse propagation along each `PathRule` for changed edges and aspects.
fn propagate_paths(
    policy: &RebacPolicy,
    spaces: (&RowSpace, &RowSpace),
    changed_edges: &[(RelationKind, EntityId, EntityId)],
    changed_aspects: &[(EntityId, Option<SchemaAspectId>)],
    affected: &mut BTreeSet<EntityId>,
    cap: usize,
) -> Result<bool, Error> {
    for rule in policy.path_rules() {
        let hops = rule.hops();
        for (step, hop) in hops.iter().enumerate() {
            let frontier: Vec<_> = changed_edges
                .iter()
                .filter(|&&(kind, ..)| kind == hop.relation())
                .map(|&(_, from, to)| match hop.direction() {
                    HopDirection::Out => from,
                    HopDirection::In => to,
                })
                .collect();
            if !walk_back(hops, step, &frontier, spaces, affected, cap)? {
                return Ok(false);
            }
            if let Some(predicate) = hop.predicate() {
                let target = predicate.field().aspect();
                let pred: Vec<_> = changed_aspects
                    .iter()
                    .filter(|&&(_, a)| a.is_none_or(|a| a == target))
                    .map(|&(entity, _)| entity)
                    .collect();
                if !walk_back(hops, step + 1, &pred, spaces, affected, cap)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// Walks `roots` backwards through `hops[..depth]` via `walks::breadth_first`.
fn walk_back(
    hops: &[worth_authz::Hop],
    depth: usize,
    roots: &[EntityId],
    (old, new): (&RowSpace, &RowSpace),
    affected: &mut BTreeSet<EntityId>,
    cap: usize,
) -> Result<bool, Error> {
    if roots.is_empty() {
        return Ok(true);
    }
    let path: Vec<_> = hops
        .iter()
        .take(depth)
        .rev()
        .map(|hop| {
            let dir = match hop.direction() {
                HopDirection::Out => EdgeDirection::In,
                HopDirection::In => EdgeDirection::Out,
            };
            (hop.relation().get(), dir)
        })
        .collect();
    let limit = WalkLimit::new(depth, cap.saturating_mul(depth.saturating_add(1)));
    let walked = breadth_first(
        &mut PairAdjacency(old, new),
        Route::Path(&path),
        roots,
        (limit, None),
    )?;
    if walked.truncated() {
        return Ok(false);
    }
    affected.extend(
        walked
            .steps()
            .iter()
            .filter(|&&(dist, _)| dist == depth)
            .map(|&(_, id)| id),
    );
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
                rows.scan(&range, |key, _| edges.extend(Edge::from_row(key)))?;
            }
        }
        for rows in [old, new] {
            if identified.is_empty() {
                break;
            }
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
                let range = RowKey::entity_range(Scope::Branch, at.cluster, entity);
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
