//! Condense the declaration graph once at open. Edges point from a reader
//! to its suppliers. Group numbers and diagnostics depend only on aspect IDs.
use super::{Catalog, Order, Schema};
use crate::{DependencyStep as Step, Error, OrderProblem, Reach};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use worth_id::{SchemaAspectId as Id, TableId};

type Graph = BTreeMap<Id, BTreeSet<Step>>;

#[derive(Default, Clone)]
pub(crate) struct GroupSet(Vec<u64>);
impl GroupSet {
    pub(crate) fn insert(&mut self, id: usize) {
        let word = id / 64;
        if self.0.len() <= word {
            self.0.resize(word + 1, 0);
        }
        if let Some(at) = self.0.get_mut(word) {
            *at |= 1u64 << (id % 64);
        }
    }
    fn extend(&mut self, other: &Self) {
        self.0.resize(self.0.len().max(other.0.len()), 0);
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a |= *b;
        }
    }
    pub(crate) fn remove(&mut self, id: usize) {
        if let Some(word) = self.0.get_mut(id / 64) {
            *word &= !(1u64 << (id % 64));
        }
    }
    pub(crate) fn contains(&self, id: usize) -> bool {
        self.0
            .get(id / 64)
            .is_some_and(|word| word & (1u64 << (id % 64)) != 0)
    }
    fn ready(&self, busy: &Self) -> bool {
        self.0
            .iter()
            .zip(&busy.0)
            .all(|(&a, &b)| crate::kernel::population_ready(a, b))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum GroupKind {
    Complete,
    Ranked { root: TableId },
    Formulas,
}
struct Group {
    recursive: bool,
    kind: GroupKind,
    before: GroupSet,
}
#[derive(Default)]
pub(crate) struct Plan {
    groups: BTreeMap<usize, Group>,
}

impl Schema {
    /// Only a recursive ranked group can consume a name before its own
    /// population closes. Other readers wait on the whole group.
    pub(crate) fn needs_rank_cuts(&self, group: usize) -> bool {
        self.0
            .plan
            .groups
            .get(&group)
            .is_some_and(|g| g.recursive && matches!(g.kind, GroupKind::Ranked { .. }))
    }
    pub(crate) fn opens(&self, group: usize, busy: &GroupSet) -> bool {
        self.0
            .plan
            .groups
            .get(&group)
            .is_some_and(|g| g.before.ready(busy))
    }
    pub(in crate::schema) fn same_rank_root(&self, a: Id, b: Id) -> bool {
        let root = |id| {
            self.producer(id)
                .and_then(|(_, d)| self.0.plan.groups.get(&d.group))
                .and_then(|g| match g.kind {
                    GroupKind::Ranked { root } => Some(root),
                    GroupKind::Complete | GroupKind::Formulas => None,
                })
        };
        root(a).is_some_and(|x| Some(x) == root(b))
    }
    pub(crate) fn completed_before(&self, writer: Id, reader: Id) -> bool {
        let Some((_, a)) = self.producer(writer) else {
            return false;
        };
        let Some((_, b)) = self.producer(reader) else {
            return false;
        };
        self.0
            .plan
            .groups
            .get(&b.group)
            .is_some_and(|g| g.before.contains(a.group))
    }
}

// Iterative Kosaraju. The reverse finish order visits reader components
// first, so reversing the resulting list gives a supplier-first traversal.
fn components(graph: &Graph) -> Vec<BTreeSet<Id>> {
    let mut reverse = BTreeMap::<_, Vec<_>>::new();
    let mut seen = BTreeSet::new();
    let mut done = Vec::new();
    for (&id, edges) in graph {
        for e in edges {
            reverse.entry(e.writer).or_default().push(id);
        }
        let mut stack = vec![(id, false)];
        while let Some((v, exit)) = stack.pop() {
            if exit {
                done.push(v);
            } else if seen.insert(v) {
                stack.push((v, true));
                stack.extend(
                    graph
                        .get(&v)
                        .into_iter()
                        .flatten()
                        .map(|e| (e.writer, false)),
                );
            }
        }
    }
    let mut groups = Vec::new();
    while let Some(start) = done.pop() {
        let mut group = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(v) = stack.pop() {
            if seen.remove(&v) {
                group.insert(v);
                stack.extend(reverse.remove(&v).unwrap_or_default());
            }
        }
        if !group.is_empty() {
            groups.push(group);
        }
    }
    groups
}

fn cycle(graph: &Graph, group: &BTreeSet<Id>, settled_only: bool) -> Error {
    let mut best = Vec::new();
    for &start in group {
        let mut queue = VecDeque::from([start]);
        let mut via = BTreeMap::<Id, Step>::new();
        'search: while let Some(id) = queue.pop_front() {
            for &step in graph.get(&id).into_iter().flatten() {
                if !group.contains(&step.writer) || settled_only && step.reach != Reach::Settled {
                    continue;
                }
                if step.writer == start {
                    let mut path = vec![step];
                    let mut cursor = id;
                    while let Some(&prev) = via.get(&cursor) {
                        path.push(prev);
                        cursor = prev.reader;
                    }
                    path.reverse();
                    if best.is_empty() || (path.len(), &path) < (best.len(), &best) {
                        best = path;
                    }
                    break 'search;
                }
                if let std::collections::btree_map::Entry::Vacant(entry) = via.entry(step.writer) {
                    entry.insert(step);
                    queue.push_back(step.writer);
                }
            }
        }
    }
    Error::ProducerOrder {
        problem: OrderProblem::Cycle,
        path: best.into_boxed_slice(),
    }
}

impl Plan {
    pub(super) fn bind(c: &mut Catalog) -> Result<Self, Error> {
        for i in 0..c.derived.len() {
            let inputs = c
                .derived
                .get(i)
                .ok_or(Error::Schema("missing producer"))?
                .structural_inputs(c);
            if let Some(d) = c.derived.get_mut(i) {
                d.observations = inputs;
            }
        }
        let mut graph = Graph::new();
        let mut targets = Graph::new();
        let mut kinds = BTreeMap::new();
        for d in &c.derived {
            let kind = match d.order {
                Order::Ranked { field, .. } => GroupKind::Ranked {
                    root: c
                        .aspects
                        .get(&field)
                        .ok_or(Error::UnknownAspect(field))?
                        .table(),
                },
                Order::Index(field)
                    if c.aspects
                        .get(&d.output)
                        .is_some_and(|a| c.emitted.contains_key(&a.table())) =>
                {
                    GroupKind::Ranked {
                        root: c
                            .aspects
                            .get(&field)
                            .ok_or(Error::UnknownAspect(field))?
                            .table(),
                    }
                }
                Order::Unranked if d.is_formula() => GroupKind::Formulas,
                Order::Unranked | Order::Index(_) => GroupKind::Complete,
            };
            kinds.insert(d.output, kind);
            graph.insert(d.output, d.dependencies(c)?);
            for &table in &d.targets {
                let step = Step {
                    reader: d.output,
                    writer: *c
                        .emitted
                        .get(&table)
                        .ok_or(Error::Schema("missing target emitter"))?,
                    observed: crate::Observed::Names(table),
                    reach: Reach::Settled,
                };
                targets.entry(d.output).or_default().insert(step);
            }
        }
        // Only mutual identity paths contract. They impose no order between
        // groups and never override a coincident settled name dependency.
        let mut identities = BTreeSet::new();
        for cohort in components(&targets) {
            for reader in &cohort {
                for &step in targets.get(reader).into_iter().flatten() {
                    if cohort.contains(&step.writer)
                        && graph.entry(*reader).or_default().insert(step)
                    {
                        identities.insert(step);
                    }
                }
            }
        }
        let components = components(&graph);
        let mut ids = BTreeMap::new();
        let mut plan = Plan::default();
        let mut levels = BTreeMap::<Id, u16>::new();
        let mut ordered: Vec<_> = components.iter().collect();
        ordered.sort_by_key(|set| set.first());
        for (id, set) in ordered.into_iter().enumerate() {
            let kind = set
                .first()
                .and_then(|v| kinds.get(v))
                .copied()
                .ok_or(Error::Schema("empty producer group"))?;
            let mut counts = BTreeMap::new();
            let mut children = BTreeMap::<_, Vec<_>>::new();
            for &v in set {
                ids.insert(v, id);
                if kinds.get(&v) != Some(&kind) {
                    return Err(cycle(&graph, set, false));
                }
                let count = counts.entry(v).or_insert(0usize);
                for &e in graph.get(&v).into_iter().flatten() {
                    if !set.contains(&e.writer) || identities.contains(&e) {
                        continue;
                    }
                    if kind == GroupKind::Complete {
                        return Err(cycle(&graph, set, false));
                    }
                    if kind != GroupKind::Formulas && e.reach == Reach::Settled {
                        *count += 1;
                        children.entry(e.writer).or_default().push(e);
                    }
                }
            }
            let mut ready: Vec<_> = counts
                .iter()
                .filter_map(|(&v, &n)| (n == 0).then_some(v))
                .collect();
            while let Some(v) = ready.pop() {
                counts.remove(&v);
                let level = *levels.entry(v).or_default();
                for e in children.remove(&v).unwrap_or_default() {
                    let next = level
                        .checked_add(1)
                        .ok_or_else(|| e.refusal(OrderProblem::DepthOverflow))?;
                    let at = levels.entry(e.reader).or_default();
                    *at = (*at).max(next);
                    if let Some(n) = counts.get_mut(&e.reader) {
                        *n -= 1;
                        if *n == 0 {
                            ready.push(e.reader);
                        }
                    }
                }
            }
            if !counts.is_empty() {
                return Err(cycle(&graph, set, true));
            }
            plan.groups.insert(
                id,
                Group {
                    recursive: set.len() > 1
                        || set.iter().any(|id| {
                            graph
                                .get(id)
                                .is_some_and(|edges| edges.iter().any(|e| e.writer == *id))
                        }),
                    kind,
                    before: GroupSet::default(),
                },
            );
        }
        let group = |v: &Id| ids.get(v).copied().ok_or(Error::Schema("missing group"));
        for set in components.iter().rev() {
            let id = group(set.first().ok_or(Error::Schema("empty group"))?)?;
            let mut before = GroupSet::default();
            let mut offset = 0;
            for v in set {
                for &e in graph.get(v).into_iter().flatten() {
                    let source = group(&e.writer)?;
                    let supplier = plan
                        .groups
                        .get(&source)
                        .ok_or(Error::Schema("missing supplier"))?;
                    if e.reach == Reach::EarlierRanks {
                        if !matches!(supplier.kind, GroupKind::Ranked { .. }) {
                            return Err(e.refusal(OrderProblem::LateInput));
                        }
                        if kinds.get(v) != Some(&supplier.kind) {
                            return Err(e.refusal(OrderProblem::WrongRoot));
                        }
                    }
                    if id != source {
                        before.insert(source);
                        before.extend(&supplier.before);
                        if e.reach == Reach::Settled
                            && matches!(supplier.kind, GroupKind::Ranked { .. })
                            && kinds.get(v) == Some(&supplier.kind)
                        {
                            let next = levels
                                .get(&e.writer)
                                .copied()
                                .unwrap_or_default()
                                .checked_add(1)
                                .ok_or_else(|| e.refusal(OrderProblem::DepthOverflow))?;
                            offset = offset.max(next);
                        }
                    }
                }
            }
            for v in set {
                let level = levels.entry(*v).or_default();
                *level = level
                    .checked_add(offset)
                    .ok_or_else(|| Error::ProducerOrder {
                        problem: OrderProblem::DepthOverflow,
                        path: graph
                            .get(v)
                            .into_iter()
                            .flatten()
                            .copied()
                            .take(1)
                            .collect(),
                    })?;
            }
            if let Some(g) = plan.groups.get_mut(&id) {
                g.before = before;
            }
        }
        for d in &mut c.derived {
            d.group = group(&d.output)?;
            d.level = levels.get(&d.output).copied().unwrap_or_default();
        }
        Ok(plan)
    }
}
