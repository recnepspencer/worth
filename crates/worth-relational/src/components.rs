//! Weak components of one admitted owner. A direct relation is its own
//! identity. A link row keeps its identity when either endpoint moves.
//! Ground and world are boundary incidences, never vertices of a solve.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::EntityId;

use super::kernel::{
    conducts, edge_phases, partition_change, prefer_member, write_label, EdgePhase, PartitionChange,
};
use super::{Error, RelationEdge};

/// The authored endpoint order is independent of weak connectivity.
/// Either end may be world (`None`). Suppression keeps the row and ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct ComponentLink {
    pub from: Option<EntityId>,
    pub to: Option<EntityId>,
    pub participates: bool,
}

/// Distinct rows and relation kinds remain distinct even on the same pair.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ComponentEdge {
    Relation(RelationEdge),
    Row(EntityId),
}

/// Final authored images for one settlement. Removing a member also
/// retracts its old incidences. Prescribing it retains them.
#[derive(Clone, Copy, Debug)]
pub enum ComponentEdit {
    Mobile(EntityId),
    Prescribed(EntityId),
    Remove(EntityId),
    Relation(RelationEdge, bool),
    Link(EntityId, Option<ComponentLink>),
}

/// Net transitions between the old and settled partitions. A split counts
/// each additional surviving piece of an old component, a join each
/// additional old component in one piece. Birth and death are label changes.
#[derive(Default, Debug)]
// v2-guard: plain-data
pub struct ComponentRepair {
    pub splits: usize,
    pub joins: usize,
    pub changes: BTreeMap<EntityId, (Option<EntityId>, Option<EntityId>)>,
    /// Member expansions during cut repair or losing members enumerated
    /// during joins. Point lookups of endpoint labels cost no walk visits.
    pub visits: BTreeMap<EntityId, usize>,
}

/// Incremental partition of the mobile members of one owner. The caller
/// supplies admitted final rows, including explicit edits for both kinds
/// of edge. No branch labels or intermediate partitions are inputs.
#[derive(Default)]
pub struct Components {
    mobile: BTreeSet<EntityId>,
    links: BTreeMap<ComponentEdge, ComponentLink>,
    incident: BTreeMap<EntityId, BTreeSet<ComponentEdge>>,
    labels: BTreeMap<EntityId, EntityId>,
    groups: BTreeMap<EntityId, BTreeSet<EntityId>>,
}

type Pair = (EntityId, EntityId);
type Neighbors = BTreeMap<EntityId, BTreeSet<EntityId>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Mobile,
    Prescribed,
    Removed,
}

#[derive(Default)]
struct Batch {
    members: BTreeMap<EntityId, Role>,
    edges: BTreeMap<ComponentEdge, Option<ComponentLink>>,
}

impl Batch {
    fn collect(edits: impl IntoIterator<Item = ComponentEdit>) -> Self {
        let mut batch = Self::default();
        for edit in edits {
            match edit {
                ComponentEdit::Mobile(id) => {
                    batch.members.insert(id, Role::Mobile);
                }
                ComponentEdit::Prescribed(id) => {
                    batch.members.insert(id, Role::Prescribed);
                }
                ComponentEdit::Remove(id) => {
                    batch.members.insert(id, Role::Removed);
                }
                ComponentEdit::Relation(edge, present) => {
                    batch.edges.insert(
                        ComponentEdge::Relation(edge),
                        present.then_some(ComponentLink {
                            from: Some(edge.from()),
                            to: Some(edge.to()),
                            participates: true,
                        }),
                    );
                }
                ComponentEdit::Link(row, link) => {
                    batch.edges.insert(ComponentEdge::Row(row), link);
                }
            }
        }
        batch
    }
}

/// Paged settlement asks for exactly the ranges the repair actually walks.
pub(crate) enum Load {
    Incident(EntityId),
    Members(EntityId),
}

impl Components {
    /// Seed a point from the opening reverse directory. A previously
    /// loaded member may already have been removed by this batch.
    pub(crate) fn restore(&mut self, member: EntityId, label: EntityId) {
        for id in [label, member] {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.labels.entry(id) {
                slot.insert(label);
                self.mobile.insert(id);
                self.groups.entry(label).or_default().insert(id);
            }
        }
    }

    pub(crate) fn restore_edges(&mut self, edges: impl IntoIterator<Item = ComponentEdit>) {
        self.install(&Batch::collect(edges));
    }

    pub fn label(&self, member: EntityId) -> Option<EntityId> {
        self.labels.get(&member).copied()
    }

    pub fn members(&self, label: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        self.groups.get(&label).into_iter().flatten().copied()
    }

    /// Includes boundary and suppressed rows in identity order.
    pub fn incidences(
        &self,
        member: EntityId,
    ) -> impl Iterator<Item = (ComponentEdge, ComponentLink)> + '_ {
        self.incident
            .get(&member)
            .into_iter()
            .flatten()
            .filter_map(|key| Some((*key, *self.links.get(key)?)))
    }

    fn pair(&self, link: ComponentLink) -> Option<Pair> {
        let (a, b) = (link.from?, link.to?);
        conducts(
            link.participates,
            self.mobile.contains(&a),
            self.mobile.contains(&b),
        )
        .then_some((a.min(b), a.max(b)))
    }

    // A mobility change can expose or cut a link whose row did not
    // change. Capture its old conducting pair before touching either end.
    fn before_images(&self, batch: &mut Batch) -> Vec<(ComponentEdge, Option<Pair>)> {
        let mut affected = BTreeSet::new();
        for (&id, &role) in &batch.members {
            if role == Role::Removed || self.mobile.contains(&id) != (role == Role::Mobile) {
                for (key, _) in self.incidences(id) {
                    affected.insert(key);
                    if role == Role::Removed {
                        batch.edges.entry(key).or_insert(None);
                    }
                }
            }
        }
        affected.extend(batch.edges.keys().copied());
        affected
            .into_iter()
            .map(|key| (key, self.links.get(&key).and_then(|&link| self.pair(link))))
            .collect()
    }

    fn install(&mut self, batch: &Batch) {
        for phase in edge_phases() {
            for (&key, &image) in &batch.edges {
                match phase {
                    EdgePhase::Remove => {
                        if let Some(link) = self.links.remove(&key) {
                            for id in [link.from, link.to].into_iter().flatten() {
                                remove_from(&mut self.incident, id, key);
                            }
                        }
                    }
                    EdgePhase::Add => {
                        if let Some(link) = image {
                            self.links.insert(key, link);
                            for id in [link.from, link.to].into_iter().flatten() {
                                self.incident.entry(id).or_default().insert(key);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Apply one commit. Repeated writes to the same key take the last
    /// image. Only mobile endpoints conduct. Incidence and mobility settle
    /// before any label is published.
    pub(crate) fn repair(
        &mut self,
        edits: impl IntoIterator<Item = ComponentEdit>,
        mut load: impl FnMut(&mut Self, Load) -> Result<(), Error>,
    ) -> Result<ComponentRepair, Error> {
        let mut batch = Batch::collect(edits);
        let old = self.before_images(&mut batch);
        self.install(&batch);
        let mut result = ComponentRepair::default();
        let mut seeds = BTreeSet::new();
        for (id, role) in batch.members {
            if role == Role::Mobile {
                if self.mobile.insert(id) {
                    seeds.insert(id);
                }
            } else if self.mobile.remove(&id) {
                result.record(id, self.label(id), None);
            }
        }
        let mut additions = Vec::new();
        let mut cut = false;
        for (key, before) in old {
            let after = self.links.get(&key).and_then(|&link| self.pair(link));
            if before == after {
                continue;
            }
            if let Some((a, b)) = before {
                cut = true;
                seeds.extend([a, b]);
            }
            if let Some(pair) = after {
                additions.push(pair);
            }
        }
        // Insertions cannot break old groups. Walk the much smaller graph
        // of labels and enumerate only the groups that change label.
        let mut joins = Neighbors::new();
        for (a, b) in additions {
            if cut {
                seeds.extend([a, b]);
            } else {
                let (u, v) = (self.label(a).unwrap_or(a), self.label(b).unwrap_or(b));
                if partition_change(u == v, true) == PartitionChange::Join {
                    joins.entry(u).or_default().insert(v);
                    joins.entry(v).or_default().insert(u);
                    seeds.extend([u, v]);
                }
            }
        }
        self.partition(seeds, (!cut).then_some(&joins), &mut result, &mut load)?;
        self.publish(&result);
        Ok(result)
    }

    // The vertices are mobile members after a cut, or whole old groups
    // (represented by their minima) for an insertion-only commit.
    fn walk_piece(
        &mut self,
        start: EntityId,
        joins: Option<&Neighbors>,
        seen: &mut BTreeSet<EntityId>,
        result: &mut ComponentRepair,
        load: &mut impl FnMut(&mut Self, Load) -> Result<(), Error>,
    ) -> Result<(EntityId, Vec<EntityId>), Error> {
        let mut piece = vec![start];
        let mut least = start;
        let mut at = 0;
        while let Some(&member) = piece.get(at) {
            at += 1;
            if prefer_member(key(member), key(least)) {
                least = member;
            }
            let mut push = |next| {
                if seen.insert(next) {
                    piece.push(next);
                }
            };
            if let Some(graph) = joins {
                for &next in graph.get(&member).into_iter().flatten() {
                    push(next);
                }
            } else {
                load(self, Load::Incident(member))?;
                result.visit(member);
                for (_, link) in self.incidences(member) {
                    if let Some((a, b)) = self.pair(link) {
                        push(if member == a { b } else { a });
                    }
                }
            }
        }
        Ok((least, piece))
    }

    fn partition(
        &mut self,
        mut seeds: BTreeSet<EntityId>,
        joins: Option<&Neighbors>,
        result: &mut ComponentRepair,
        load: &mut impl FnMut(&mut Self, Load) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        let mut settled = BTreeMap::new();
        while let Some(start) = seeds.pop_first() {
            if !self.mobile.contains(&start) || !seen.insert(start) {
                continue;
            }
            let (least, piece) = self.walk_piece(start, joins, &mut seen, result, load)?;
            let mut prior = BTreeSet::new();
            for member in piece {
                let old = self.label(member);
                if let Some(label) = old {
                    prior.insert(label);
                    if joins.is_some() {
                        if label != least {
                            load(self, Load::Members(label))?;
                            for id in self.members(label) {
                                result.visit(id);
                                result.record(id, old, Some(least));
                            }
                        }
                        continue;
                    }
                }
                result.record(member, old, Some(least));
            }
            // Each distinct old/new overlap after the first on either
            // side contributes exactly one split or join respectively.
            let mut first = None;
            for label in prior {
                let previous = settled.entry(label).or_insert(least);
                if partition_change(true, *previous == least) == PartitionChange::Split {
                    result.splits += 1;
                }
                if partition_change(*first.get_or_insert(label) == label, true)
                    == PartitionChange::Join
                {
                    result.joins += 1;
                }
            }
        }
        Ok(())
    }

    fn publish(&mut self, result: &ComponentRepair) {
        for (&member, &(old, next)) in &result.changes {
            if let Some(label) = old {
                remove_from(&mut self.groups, label, member);
            }
            if let Some(label) = next {
                self.labels.insert(member, label);
                self.groups.entry(label).or_default().insert(member);
            } else {
                self.labels.remove(&member);
            }
        }
    }
}

fn key(id: EntityId) -> (u32, u64, u32) {
    (id.table().get(), id.slot(), id.generation())
}

fn remove_from<T: Ord>(map: &mut BTreeMap<EntityId, BTreeSet<T>>, id: EntityId, item: T) {
    if let Some(items) = map.get_mut(&id) {
        items.remove(&item);
        if items.is_empty() {
            map.remove(&id);
        }
    }
}

impl ComponentRepair {
    fn record(&mut self, id: EntityId, old: Option<EntityId>, next: Option<EntityId>) {
        if write_label(old.map(key), next.map(key)) {
            self.changes.insert(id, (old, next));
        }
    }

    fn visit(&mut self, id: EntityId) {
        *self.visits.entry(id).or_default() += 1;
    }
}
