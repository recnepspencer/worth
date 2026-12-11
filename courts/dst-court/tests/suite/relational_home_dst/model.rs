//! The relational simulator's oracle: every commit's rows as plain maps,
//! the commit DAG with parents, undo groups and effects, branch refs with
//! their redo tips, and the home-wide security plane, effect ledger, keyed
//! receipts and fired schedules — none of which any branch movement may
//! rewind. Merges, cherry-picks and reverts are one brute-force three-way
//! rule over row keys, decided against every maximal common ancestor.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_relational::Sharing;
use worth_value::{Timestamp, Value};

/// The model's key of an entity's directory row: its placement.
pub(super) const DIR: u32 = 0;
pub(super) type Key = (EntityId, u32);
pub(super) type Rows = BTreeMap<Key, Vec<Value>>;

/// Rights bits the model tracks for the guest.
pub(super) const READ: u8 = 1;
pub(super) const SENSITIVE: u8 = 2;

#[derive(Clone, Debug)]
pub(super) struct Node {
    pub(super) parents: Vec<CommitId>,
    pub(super) rows: Arc<Rows>,
    pub(super) effects: Vec<u64>,
    pub(super) group: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Effect {
    Pending,
    /// Claimed by an incarnation that has since died.
    InFlight,
    Accepted,
    Completed,
    Uncertain,
    Failed,
    Cancelled,
}

impl Effect {
    pub(super) fn was_sent(self) -> bool {
        !matches!(self, Self::Pending | Self::Cancelled)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Branch {
    pub(super) head: CommitId,
    pub(super) redo: Option<CommitId>,
    pub(super) sharing: Sharing,
    /// The undo group a new commit joins unless it sets its own: the
    /// group of the branch's last commit.
    pub(super) group: u64,
    /// The protection row the home plane holds for the branch.
    pub(super) protection: BranchProtection,
}

/// The guest's grants: one on the public scope, and branch grants by id.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Grants {
    pub(super) scope: Option<(EntityId, u8)>,
    pub(super) branch: BTreeMap<BranchId, BTreeMap<EntityId, u8>>,
}

#[derive(Clone, Debug)]
pub(super) struct Model {
    pub(super) commits: BTreeMap<CommitId, Node>,
    pub(super) branches: BTreeMap<BranchId, Branch>,
    pub(super) grants: Grants,
    pub(super) effects: BTreeMap<u64, Effect>,
    pub(super) receipts: BTreeMap<(BranchId, [u8; 32]), ([u8; 32], Timestamp)>,
    /// The simulation's one schedule, once defined.
    pub(super) schedule: Option<EntityId>,
    /// Every frontier the schedule's home row may hold: one, unless a
    /// crash left an activation undecided.
    pub(super) frontiers: Vec<Option<Front>>,
}

/// A schedule frontier: when it activated, how often it fired, when next.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Front {
    pub(super) activation: u64,
    pub(super) fired: u64,
    pub(super) due: u64,
}

/// A three-way decision over keys: the rows it writes, the keys it could
/// not decide, and the aspect rows it would leave without an entity.
pub(super) struct Merged {
    pub(super) rows: Rows,
    pub(super) conflicts: BTreeSet<Key>,
    pub(super) orphans: usize,
}

impl Model {
    pub(super) fn new(main: BranchId, genesis: CommitId) -> Self {
        let node = Node {
            parents: Vec::new(),
            rows: Arc::default(),
            effects: Vec::new(),
            group: 0,
        };
        let branch = Branch {
            head: genesis,
            redo: None,
            sharing: Sharing::Private,
            group: 0,
            protection: BranchProtection::open(),
        };
        Self {
            commits: BTreeMap::from([(genesis, node)]),
            branches: BTreeMap::from([(main, branch)]),
            grants: Grants::default(),
            effects: BTreeMap::new(),
            receipts: BTreeMap::new(),
            schedule: None,
            frontiers: vec![None],
        }
    }

    pub(super) fn head(&self, branch: BranchId) -> CommitId {
        self.branches[&branch].head
    }

    pub(super) fn rows(&self, branch: BranchId) -> &Arc<Rows> {
        &self.commits[&self.head(branch)].rows
    }

    /// A commit on `branch` over its head (`source`: a merge's second
    /// parent), in undo group `group` or else the branch's current one.
    pub(super) fn advance(
        &mut self,
        branch: BranchId,
        id: CommitId,
        rows: Rows,
        effects: Vec<u64>,
        group: Option<u64>,
        source: Option<CommitId>,
    ) {
        let reference = self.branches.get_mut(&branch).expect("known branch");
        let parents = std::iter::once(reference.head).chain(source).collect();
        let group = group.unwrap_or(reference.group);
        reference.head = id;
        reference.redo = None;
        reference.group = group;
        for effect in &effects {
            self.effects.insert(*effect, Effect::Pending);
        }
        self.commits.insert(
            id,
            Node {
                parents,
                rows: Arc::new(rows),
                effects,
                group,
            },
        );
    }

    /// A commit the home answered for `branch`: a new head over the old
    /// one, or none (or the head itself) for one that changed no rows,
    /// whose effects then belong to no commit.
    pub(super) fn land(
        &mut self,
        branch: BranchId,
        id: Option<CommitId>,
        rows: Rows,
        effects: Vec<u64>,
        group: Option<u64>,
    ) {
        match id {
            Some(id) if id != self.head(branch) => {
                assert!(
                    !self.commits.contains_key(&id),
                    "the home answered an existing commit {id} as new"
                );
                self.advance(branch, id, rows, effects, group, None);
            }
            _ => {
                assert_eq!(
                    **self.rows(branch),
                    rows,
                    "a commit that left the head in place changed rows"
                );
                // Its effects are home rows alone: no undo of the branch reaches them.
                for effect in effects {
                    self.effects.insert(effect, Effect::Pending);
                }
            }
        }
    }

    /// What `undo` of `branch` rewinds, and where to.
    pub(super) fn undo_span(&self, branch: BranchId) -> Option<(Vec<CommitId>, CommitId)> {
        let mut node = self.head(branch);
        let group = self.commits[&node].group;
        let mut undone = Vec::new();
        while let Some(&parent) = self.commits[&node].parents.first() {
            undone.push(node);
            let next = &self.commits[&parent];
            if group == 0 || next.group != group || next.parents.is_empty() {
                return Some((undone, parent));
            }
            node = parent;
        }
        None
    }

    /// What `redo` of `branch` replays, and where to.
    pub(super) fn redo_span(&self, branch: BranchId) -> Option<(Vec<CommitId>, CommitId)> {
        let reference = &self.branches[&branch];
        let mut node = reference.redo?;
        let mut chain = Vec::new();
        while node != reference.head {
            chain.push(node);
            node = *self.commits[&node].parents.first()?;
        }
        chain.reverse();
        let group = self.commits[chain.first()?].group;
        let span = if group == 0 {
            1
        } else {
            chain
                .iter()
                .take_while(|commit| self.commits[commit].group == group)
                .count()
        };
        chain.truncate(span);
        let to = *chain.last()?;
        Some((chain, to))
    }

    pub(super) fn ancestors(&self, commit: CommitId) -> BTreeSet<CommitId> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![commit];
        while let Some(next) = stack.pop() {
            if seen.insert(next) {
                stack.extend(self.commits[&next].parents.iter().copied());
            }
        }
        seen
    }

    /// Every maximal common ancestor of `a` and `b`, by brute force.
    pub(super) fn bases(&self, a: CommitId, b: CommitId) -> Vec<CommitId> {
        let common: BTreeSet<CommitId> = self
            .ancestors(a)
            .intersection(&self.ancestors(b))
            .copied()
            .collect();
        let below: BTreeSet<CommitId> = common
            .iter()
            .flat_map(|commit| {
                self.ancestors(*commit)
                    .into_iter()
                    .filter(move |found| found != commit)
            })
            .collect();
        common.difference(&below).copied().collect()
    }

    /// Merges `source` into `target` as the engine must: up to date, a
    /// fast-forward, or a three-way over every base.
    pub(super) fn plan_merge(&self, target: CommitId, source: CommitId) -> (Vec<CommitId>, Merged) {
        let bases = self.bases(target, source);
        let rows: Vec<&Rows> = bases.iter().map(|base| &*self.commits[base].rows).collect();
        let (into, from) = (&*self.commits[&target].rows, &*self.commits[&source].rows);
        let mut keys = BTreeSet::new();
        for base in &rows {
            keys.extend(changed(base, into));
            keys.extend(changed(base, from));
        }
        (bases, three_way(&rows, into, from, &keys))
    }

    /// The guest's rights on a row of `scope`: its scope grant alone, since
    /// a grant on a branch opens the branch and never its rows.
    pub(super) fn guest_rights(&self, scope: i64) -> u8 {
        self.grants
            .scope
            .filter(|_| scope == super::PUBLIC.get() as i64)
            .map_or(0, |grant| grant.1)
    }
}

/// The keys whose rows differ between `a` and `b`.
pub(super) fn changed(a: &Rows, b: &Rows) -> BTreeSet<Key> {
    let keys: BTreeSet<&Key> = a.keys().chain(b.keys()).collect();
    keys.into_iter()
        .filter(|key| a.get(key) != b.get(key))
        .copied()
        .collect()
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Outcome {
    Target,
    Source,
    Conflict,
}

/// The engine's key-granular three-way rule over `keys`: one-sided changes
/// win, equal changes agree, both-sided changes conflict, and bases that
/// disagree on a key's outcome conflict.
pub(super) fn three_way(
    bases: &[&Rows],
    target: &Rows,
    source: &Rows,
    keys: &BTreeSet<Key>,
) -> Merged {
    let mut rows = target.clone();
    let mut conflicts = BTreeSet::new();
    for key in keys {
        let (into, from) = (target.get(key), source.get(key));
        if into == from {
            continue;
        }
        let outcomes: Vec<Outcome> = bases
            .iter()
            .map(|base| match base.get(key) {
                base if base == from => Outcome::Target,
                base if base == into => Outcome::Source,
                _ => Outcome::Conflict,
            })
            .collect();
        match outcomes.first() {
            Some(first) if outcomes.iter().all(|outcome| outcome == first) => match first {
                Outcome::Target => {}
                Outcome::Source => match from {
                    Some(fields) => drop(rows.insert(*key, fields.clone())),
                    None => drop(rows.remove(key)),
                },
                Outcome::Conflict => drop(conflicts.insert(*key)),
            },
            _ => drop(conflicts.insert(*key)),
        }
    }
    let orphans = rows
        .keys()
        .filter(|(entity, aspect)| *aspect != DIR && !rows.contains_key(&(*entity, DIR)))
        .count();
    Merged {
        rows,
        conflicts,
        orphans,
    }
}

pub(super) fn int_of(fields: Option<&Vec<Value>>, at: usize) -> Option<i64> {
    match fields?.get(at)? {
        Value::Int(value) => Some(*value),
        _ => None,
    }
}

pub(super) fn entity_of(fields: Option<&Vec<Value>>) -> Option<EntityId> {
    match fields?.first()? {
        Value::Entity(entity) => Some(*entity),
        _ => None,
    }
}

fn aspect(rows: &Rows, entity: EntityId, aspect: SchemaAspectId) -> Option<&Vec<Value>> {
    rows.get(&(entity, aspect.get()))
}

/// Whether a derived output of `subject` reads `entity`: no co-disclosure
/// class is declared, so only its own row; any other reads as never written.
pub(super) fn reads(subject: EntityId, entity: EntityId) -> bool {
    subject == entity
}

/// The cold recomputation of a formula: `TARGET -> VALUE`, or 0.
pub(super) fn result_of(rows: &Rows, formula: EntityId) -> i64 {
    let cell = entity_of(aspect(rows, formula, super::TARGET))
        .filter(|cell| reads(formula, *cell) && rows.contains_key(&(*cell, DIR)));
    cell.and_then(|cell| int_of(aspect(rows, cell, super::VALUE), 0))
        .unwrap_or(0)
}

/// The cold recomputation of a stage: its formula's result times 100 plus
/// one, or -1 once the formula is gone or unread.
pub(super) fn staged_of(rows: &Rows, stage: EntityId) -> i64 {
    match entity_of(aspect(rows, stage, super::UPSTREAM)).filter(|f| reads(stage, *f)) {
        Some(formula) if rows.contains_key(&(formula, DIR)) => result_of(rows, formula) * 100 + 1,
        _ => -1,
    }
}

/// Every entity of `rows`, with its scope.
pub(super) fn entities(rows: &Rows) -> impl Iterator<Item = (EntityId, i64)> + '_ {
    rows.iter()
        .filter(|((_, aspect), _)| *aspect == DIR)
        .map(|((entity, _), fields)| (*entity, int_of(Some(fields), 0).unwrap_or(0)))
}
