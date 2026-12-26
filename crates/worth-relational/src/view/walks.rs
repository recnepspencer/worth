//! Walks on a read view: an entity the audience may not see is never
//! entered, so the walk never passes through it, and neither its
//! reachability, its distance nor its existence shows in the answer. An
//! edge is seen only between two visible entities, and an identified
//! edge only when the audience may also see the row it follows: a hidden
//! edge answers exactly as an absent one.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use worth_authz::Disclosure;
use worth_id::{EntityId, SchemaAspectId};

use super::lookup::DisclosedLookup;
use super::{DisclosedFields, ReadView};
use crate::rows::{named, out_key, Edge, RowKey, RowSpace, Scope, SystemCluster};
use crate::schema::EdgeDirection;
use crate::walks::{adjacent, breadth_first, Adjacency, Route, WalkLimit, Walked};
use crate::Error;

/// How membership in the disclosed graph changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EdgeChangeKind {
    Added,
    Removed,
}

/// One directed relation whose disclosed presence changed between views.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EdgeDiff {
    pub kind: u32,
    pub from: EntityId,
    pub to: EntityId,
    pub change: EdgeChangeKind,
}

/// Adjacency over `rows` as one disclosure shows it: a view's own rows, or
/// rows no commit holds yet, such as those a merge would land.
pub(super) struct Disclosed<'a, 'd> {
    rows: &'a RowSpace,
    disclosure: &'a Disclosure<'d>,
    remaining: Option<usize>,
    truncated: bool,
}

impl<'a, 'd> Disclosed<'a, 'd> {
    pub(super) fn over(rows: &'a RowSpace, disclosure: &'a Disclosure<'d>) -> Self {
        Self {
            rows,
            disclosure,
            remaining: None,
            truncated: false,
        }
    }
}

impl Disclosed<'_, '_> {
    /// Whether the audience may follow an edge whose half holds `fields`:
    /// any plain edge, and an identified one whose row it may see.
    fn follows(&mut self, fields: &crate::rows::StoredCell) -> Result<bool, Error> {
        match named(fields) {
            Some(row) => self.admits(row),
            None => Ok(true),
        }
    }
}

impl Adjacency for Disclosed<'_, '_> {
    type Fault = Error;

    fn scan(
        &mut self,
        range: &RangeInclusive<RowKey>,
        each: &mut dyn FnMut(EntityId),
    ) -> Result<(), Error> {
        let rows = self.rows;
        rows.scan_while(range, |key, half| {
            if !self.follows(half.cell())? {
                return Ok(true);
            }
            let neighbour = key.item();
            if let Some(left) = self.remaining {
                // A hidden endpoint must not consume the last slot or
                // signal truncation when the budget is exactly full.
                if !self.admits(neighbour)? {
                    return Ok(true);
                }
                if left == 0 {
                    self.truncated = true;
                    return Ok(false);
                }
                self.remaining = Some(left - 1);
            }
            each(neighbour);
            Ok(true)
        })
    }

    fn truncated(&self) -> bool {
        self.truncated
    }

    fn admits(&mut self, entity: EntityId) -> Result<bool, Error> {
        let Some(placement) = self.rows.placement(entity)? else {
            return Ok(false);
        };
        Ok(matches!(
            ReadView::disclose_placement(entity, placement, self.disclosure)?,
            DisclosedLookup::Visible(_)
        ))
    }
}

impl ReadView {
    /// Changes to [disclosed adjacency](Self::related), in ascending
    /// (relation kind, source, target) order. As for [row diffs](Self::diff_from),
    /// the views must share a home, principal and purpose. Each side checks
    /// both endpoints and any identified edge row under its own authority.
    /// Rewiring a visible edge removes the old pair and adds the new one.
    pub fn edge_diff_from(&self, from: &ReadView) -> Result<Vec<EdgeDiff>, Error> {
        let candidates = self.edge_candidates(from)?;
        let (old, new) = (from.rows(), self.rows());
        let mut changes = Vec::new();
        from.disclose(|before_d| {
            self.disclose(|after_d| {
                let mut before_admit = std::collections::BTreeMap::new();
                let mut after_admit = std::collections::BTreeMap::new();
                let mut before_reader = Disclosed::over(old, before_d);
                let mut after_reader = Disclosed::over(new, after_d);
                for edge in candidates {
                    // References to home records share the index but are not relations.
                    if edge.references_record() {
                        continue;
                    }
                    let Edge {
                        kind,
                        from: source,
                        to,
                    } = edge;
                    self.schema.relation(kind)?;
                    let before =
                        edge_visible(old, &mut before_reader, &mut before_admit, kind, source, to)?;
                    let after =
                        edge_visible(new, &mut after_reader, &mut after_admit, kind, source, to)?;
                    let change = match (before, after) {
                        (false, true) => EdgeChangeKind::Added,
                        (true, false) => EdgeChangeKind::Removed,
                        _ => continue,
                    };
                    changes.push(EdgeDiff {
                        kind,
                        from: source,
                        to,
                        change,
                    });
                }
                Ok(())
            })
        })?;
        Ok(changes)
    }

    fn edge_candidates(&self, from: &Self) -> Result<BTreeSet<Edge>, Error> {
        let (old, new) = (from.rows(), self.rows());
        let same_filter = self.same_filter(from)?;
        if same_filter || super::diff_scope::incremental_eligible(self, from)? {
            let (rows, entered) = old.diff(new)?;
            self.note_entered(entered);
            if let Some(affected) =
                super::diff_scope::affected_entities(self, from, &rows, same_filter)?
            {
                let mut edges: BTreeSet<Edge> = rows
                    .iter()
                    .filter_map(|row| Edge::from_out_row(&row.key))
                    .collect();
                if !affected.is_empty() {
                    super::diff_scope::incident_edges(self, (old, new), &affected, &mut edges)?;
                }
                return Ok(edges);
            }
        }
        // A different home-tier filter or large propagation can change even
        // untouched edges. Each directed pair needs only its forward half.
        let range = RowKey::cluster_range(Scope::Branch, SystemCluster::RelationOut.id());
        let mut edges = BTreeSet::new();
        for rows in [old, new] {
            rows.scan(&range, |key, _| edges.extend(Edge::from_out_row(key)))?;
        }
        Ok(edges)
    }

    /// Changes to the stored edges of memoized relations, disclosed under
    /// the same authority at both commits. The memo also tracks both
    /// endpoint tables and partitions by epoch for changes of visibility.
    /// Visit one changed pair per kind or every pair for owner tracking.
    /// Each commit's edges are those it showed while it was the head, so
    /// what a memo keeps of the pair stands under every later head.
    pub fn changed_adjacency_from(
        &self,
        from: &Self,
        mut kinds: BTreeSet<u32>,
        per_owner: bool,
        visit: &mut dyn FnMut(u32, EntityId, EntityId),
    ) -> Result<(), Error> {
        if self.root.home != from.root.home
            || self.posture()? != from.posture()?
            || self.relation_epoch() != from.relation_epoch()
        {
            return Err(Error::ForeignView);
        }
        let (then, now) = (from.as_then_read(), self.as_then_read());
        let (from, to) = (then.as_ref().unwrap_or(from), now.as_ref().unwrap_or(self));
        let (rows, entered) = from.rows().diff(to.rows())?;
        self.note_entered(entered);
        for row in rows {
            if let Some(edge) = Edge::from_out_row(&row.key)
                && kinds.contains(&edge.kind)
                && from.related(edge.kind, edge.from, edge.to)?
                    != to.related(edge.kind, edge.from, edge.to)?
            {
                visit(edge.kind, edge.from, edge.to);
                if !per_owner {
                    kinds.remove(&edge.kind);
                    if kinds.is_empty() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn over_relation<R>(
        &self,
        relation: u32,
        read: impl FnOnce(&mut Disclosed<'_, '_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.schema.relation(relation)?;
        self.disclose(|disclosure| read(&mut Disclosed::over(self.rows(), disclosure)))
    }

    /// Walk the union in both directions and project its rows under one
    /// disclosure. Each visible adjacency entry costs one edge visit,
    /// including the return visit from the other endpoint.
    pub fn component_fields(
        &self,
        root: EntityId,
        relations: &[u32],
        (rows, edges): (usize, usize),
        aspects: &[SchemaAspectId],
    ) -> Result<(Walked, Vec<DisclosedFields>), Error> {
        let mut hops = Vec::new();
        for relation in relations.iter().copied().collect::<BTreeSet<_>>() {
            let declared = self.schema.relation(relation)?;
            for found in [declared.from(), declared.to()] {
                if found != root.table() {
                    return Err(Error::WrongTable {
                        expected: root.table(),
                        found,
                    });
                }
            }
            hops.push((relation, EdgeDirection::Both));
        }
        self.disclose(|disclosure| {
            let mut reader = Disclosed::over(self.rows(), disclosure);
            reader.remaining = Some(edges);
            let limit = WalkLimit::new(usize::MAX, rows);
            let walked = breadth_first(&mut reader, Route::Union(&hops), &[root], (limit, None))?;
            let ids: Vec<_> = walked.steps().iter().map(|&(_, id)| id).collect();
            let fields = self.fields_in(disclosure, &ids, None, aspects, None)?;
            Ok((walked, fields))
        })
    }

    /// Every visible entity reachable from a visible root over `relation`
    /// within `limit`, each root at distance 0 and every other entity at
    /// its distance from the nearest root, in canonical
    /// `(distance, EntityId)` order. Empty when no root is visible.
    pub fn walk(
        &self,
        (relation, direction): (u32, EdgeDirection),
        roots: &[EntityId],
        limit: WalkLimit,
    ) -> Result<Walked, Error> {
        self.over_relation(relation, |reader| {
            breadth_first(reader, (relation, direction), roots, (limit, None))
        })
    }

    /// The visible entities one visible edge of `relation` away from
    /// `from` in `direction`, `from` itself when it has such an edge to
    /// itself, in `EntityId` order, at most `rows` of them. Empty when
    /// `from` is not visible.
    pub fn adjacent(
        &self,
        (relation, direction): (u32, EdgeDirection),
        from: EntityId,
        rows: usize,
    ) -> Result<Walked, Error> {
        self.over_relation(relation, |reader| {
            adjacent(reader, (relation, direction), from, rows)
        })
    }

    /// Visible one-hop pairs in source then target order. Each distinct
    /// source uses the remaining entry limit, including a zero limit to
    /// determine whether another visible pair exists.
    pub fn adjacent_many(
        &self,
        route: (u32, EdgeDirection),
        sources: &[EntityId],
        rows: usize,
    ) -> Result<(Vec<(EntityId, EntityId)>, bool), Error> {
        self.over_relation(route.0, |reader| {
            // A single directed range already orders distinct neighbors.
            // Bound the scan itself before adjacent collects its level.
            // Both directions can contain the same neighbor twice.
            if route.1 != EdgeDirection::Both {
                reader.remaining = Some(rows);
            }
            let mut pairs = Vec::new();
            for from in sources.iter().copied().collect::<BTreeSet<_>>() {
                let step = adjacent(reader, route, from, rows - pairs.len())?;
                pairs.extend(step.steps().iter().map(|&(_, to)| (from, to)));
                if step.truncated() || reader.truncated {
                    return Ok((pairs, true));
                }
            }
            Ok((pairs, false))
        })
    }

    /// Whether the audience sees an edge of `relation` from `from` to
    /// `to`: both ends visible, the edge held, and, for an identified
    /// edge, its row visible. A hidden end or edge answers `false` as an
    /// absent one does.
    pub fn related(&self, relation: u32, from: EntityId, to: EntityId) -> Result<bool, Error> {
        self.over_relation(relation, |reader| {
            if !reader.admits(from)? || !reader.admits(to)? {
                return Ok(false);
            }
            match self.rows().get(&out_key(from, relation, to))? {
                Some(half) => reader.follows(half.cell()),
                None => Ok(false),
            }
        })
    }

    /// Whether `to` is reachable from `from` along `relation`'s edges,
    /// through visible entities and edges only.
    pub fn reaches(&self, relation: u32, from: EntityId, to: EntityId) -> Result<bool, Error> {
        let walked = self.over_relation(relation, |reader| {
            let stop = (WalkLimit::UNBOUNDED, Some(to));
            breadth_first(reader, (relation, EdgeDirection::Out), &[from], stop)
        })?;
        Ok(walked.steps().iter().any(|(_, entity)| *entity == to))
    }
}

fn admits_cached(
    reader: &mut Disclosed<'_, '_>,
    cache: &mut std::collections::BTreeMap<EntityId, bool>,
    entity: EntityId,
) -> Result<bool, Error> {
    if let Some(&allowed) = cache.get(&entity) {
        return Ok(allowed);
    }
    let allowed = reader.admits(entity)?;
    cache.insert(entity, allowed);
    Ok(allowed)
}

fn edge_visible(
    rows: &RowSpace,
    reader: &mut Disclosed<'_, '_>,
    cache: &mut std::collections::BTreeMap<EntityId, bool>,
    kind: u32,
    from: EntityId,
    to: EntityId,
) -> Result<bool, Error> {
    if !admits_cached(reader, cache, from)? || !admits_cached(reader, cache, to)? {
        return Ok(false);
    }
    match rows.get(&out_key(from, kind, to))? {
        Some(half) => match named(half.cell()) {
            Some(row) => admits_cached(reader, cache, row),
            None => Ok(true),
        },
        None => Ok(false),
    }
}
