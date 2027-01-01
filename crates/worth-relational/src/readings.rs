//! Ephemeral, branch-local graphs of released readings. Only publication
//! advances positions. A lease retires its graph node independently of
//! callers that still hold the immutable output.
mod answer_line;
mod family;
pub use answer_line::{AnswerLine, CheckedPrefix, LineKey, LineSettled, LineStep};
pub use family::{FamilyCustody, FamilyOwner};
mod branch;
mod effect_line;
pub use effect_line::EffectEvidence;
mod recorded;
mod stored;
use crate::{commit::Step, DbRoot, Error, ReadView, RowChange, Staged};
use branch::{Branch, Node};
pub use recorded::{PageRoutes, ReadSession, RecipeStamp, RecordedRead, RecordedReads};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroUsize;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
pub use stored::{reads_installed, DecodedRead, ReadSource, StoredReads};
use worth_id::{BranchId, CommitId, EntityId};
use worth_signal::NodeId;

mod lease;
pub use lease::ReadingLease;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct RecipeKey([u8; 32]);
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
// v2-guard: plain-data
pub struct ReadingKey {
    pub recipe: RecipeKey,
    branch: BranchId,
    posture: [u8; 32],
    epoch: Option<CommitId>,
    policy_bound: bool,
    principal: EntityId,
    purpose: Option<worth_authz::PurposeId>,
}
type AudienceKey = (RecipeKey, EntityId, Option<worth_authz::PurposeId>);
impl ReadingKey {
    fn audience_key(self) -> AudienceKey {
        (self.recipe, self.principal, self.purpose)
    }

    pub fn new(recipe: [u8; 32], posture: [u8; 32], view: &ReadView) -> Self {
        let audience = view.audience();
        Self {
            recipe: RecipeKey(recipe),
            branch: view.branch(),
            posture,
            epoch: Some(view.relation_epoch()),
            policy_bound: crate::relation_bound(view.schema().policy()),
            principal: audience.principal(),
            purpose: audience.purpose(),
        }
    }
    pub fn branch(self) -> BranchId {
        self.branch
    }
    // Exact observations can cross placements only without a relation policy.
    fn across_placements(mut self) -> Self {
        if !self.policy_bound {
            self.epoch = None;
        }
        self
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ReadingId {
    branch: BranchId,
    node: NodeId,
    generation: u64,
}
type Retired = Arc<Mutex<Vec<ReadingId>>>;
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadsToCompare {
    Crossed(BTreeSet<usize>),
    All,
}
#[derive(Clone, Copy)]
pub struct Compared {
    revision: u64,
    position: u64,
}
pub enum Standing {
    Current(ReadingId),
    Compare {
        id: ReadingId,
        basis: CommitId,
        reads: ReadsToCompare,
        token: Compared,
    },
    Unknown,
}
// v2-guard: plain-data
pub struct Candidate {
    pub id: ReadingId,
    pub at: CommitId,
    pub posture: [u8; 32],
}
pub struct Readings {
    max_branches: NonZeroUsize,
    max_positions: NonZeroUsize,
    branches: BTreeMap<BranchId, Branch>,
    parents: BTreeMap<BranchId, (BranchId, CommitId)>,
    retired: Retired,
    tick: u64,
    marked: u64,
    invalidated: Vec<ReadingId>,
}
impl Readings {
    pub fn new(max_branches: NonZeroUsize, max_positions: NonZeroUsize) -> Self {
        Self {
            max_branches,
            max_positions,
            branches: BTreeMap::new(),
            parents: BTreeMap::new(),
            retired: Retired::default(),
            tick: 0,
            marked: 0,
            invalidated: Vec::new(),
        }
    }

    /// The exact leases invalidated by graph limits since the last drain.
    pub fn take_invalidations(&mut self) -> Vec<ReadingId> {
        std::mem::take(&mut self.invalidated)
    }
    fn discard(&mut self, branch: &BranchId) {
        if let Some(removed) = self.branches.remove(branch) {
            self.invalidated
                .extend(removed.nodes.iter().map(|(&node, n)| ReadingId {
                    branch: *branch,
                    node,
                    generation: n.generation,
                }));
        }
    }
    pub fn counts(&mut self) -> (u64, usize) {
        self.drain();
        (
            self.marked,
            self.branches.values().map(|b| b.nodes.len()).sum(),
        )
    }
    fn drain(&mut self) {
        let retired = std::mem::take(
            &mut *self
                .retired
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for id in retired {
            if let Some(b) = self.branches.get_mut(&id.branch)
                && b.nodes
                    .get(&id.node)
                    .is_some_and(|n| n.generation == id.generation)
                && b.remove(id.node).is_err()
            {
                self.discard(&id.branch);
            }
        }
    }
    /// Register the published head under Home's publication lock.
    pub fn track(&mut self, root: &DbRoot, branch: BranchId) -> Result<(), Error> {
        self.drain();
        self.tick += 1;
        if let Some(b) = self.branches.get_mut(&branch) {
            b.used = self.tick;
            return Ok(());
        }
        let mut state = Branch::new(root, branch)?;
        if self.branches.len() >= self.max_branches.get()
            && let Some((&old, _)) = self.branches.iter().min_by_key(|(_, b)| b.used)
        {
            self.discard(&old);
        }
        state.used = self.tick;
        self.branches.insert(branch, state);
        Ok(())
    }
    /// Process a published transition. No failure of derived state can refuse a write.
    pub fn publish(
        &mut self,
        step: &Staged,
        roots: (&DbRoot, &DbRoot),
        schema: &crate::Schema,
        changes: Option<&[RowChange]>,
    ) {
        self.drain();
        let (before, after) = roots;
        for edit in &step.steps {
            match edit {
                Step::Fork(worth_id::BranchTransition { from, branch: to }, _) => {
                    if let Ok(reference) = after.reference(*to) {
                        self.parents.insert(*to, (*from, reference.head()));
                    }
                }
                Step::Ref(branch, None) => {
                    self.discard(branch);
                    self.parents.remove(branch);
                }
                Step::Ref(branch, Some(reference)) => {
                    if let Some(b) = self.branches.get_mut(branch)
                        && b.head != reference.head()
                    {
                        let advanced =
                            changes
                                .filter(|_| step.branch == Some(*branch))
                                .and_then(|rows| {
                                    let head = after.head(*branch).ok()?;
                                    let areas = if b.areas.is_empty() {
                                        Vec::new()
                                    } else {
                                        crate::indexes::reading_crossings(
                                            schema,
                                            (
                                                &before.head(*branch).ok()?.snapshot.rows,
                                                &head.snapshot.rows,
                                            ),
                                            rows,
                                            b.areas.keys().copied(),
                                        )
                                        .ok()?
                                    };
                                    b.advance(
                                        reference.head(),
                                        rows,
                                        &head.snapshot.rows,
                                        areas,
                                        self.max_positions,
                                    )
                                    .ok()
                                });
                        if let Some(n) = advanced {
                            self.marked += n;
                        } else {
                            self.discard(branch);
                        }
                    }
                }
                Step::Home { .. }
                | Step::Graph(_)
                | Step::Derived(..)
                | Step::DropPlane(_)
                | Step::Incarnation(_) => {}
            }
        }
    }
    pub fn admit(
        &mut self,
        key: ReadingKey,
        at: CommitId,
        reads: &RecordedReads,
    ) -> Result<ReadingLease, Error> {
        self.drain();
        self.tick += 1;
        let b = self
            .branches
            .get_mut(&key.branch)
            .ok_or(Error::UnknownBranch(key.branch))?;
        b.used = self.tick;
        let key = if reads.compares_placements() {
            key.across_placements()
        } else {
            key
        };
        if let Some(list) = b.variants.get(&key)
            && list.len() >= 8
            && let Some(&old) = list.front()
        {
            if let Some(n) = b.nodes.get(&old) {
                self.invalidated.push(ReadingId {
                    branch: key.branch,
                    node: old,
                    generation: n.generation,
                });
            }
            b.remove(old)?;
        }
        let node = b.install(reads)?;
        let id = ReadingId {
            branch: key.branch,
            node,
            generation: self.tick,
        };
        let live = Arc::new(AtomicBool::new(true));
        let mut value = Node {
            signal: node,
            children: BTreeSet::new(),
            suspect: false,
            key,
            generation: self.tick,
            basis: at,
            tracked: None,
            frontier: ReadsToCompare::All,
            spans: VecDeque::new(),
            revision: 0,
            live: live.clone(),
        };
        if let Some(position) = b.position_of(at) {
            value.confirmed(position, (at == b.head).then_some(at));
        }
        b.subscribe(node, &mut value, reads);
        b.nodes.insert(node, value);
        b.by_audience
            .entry(key.audience_key())
            .or_default()
            .insert(node);
        b.variants.entry(key).or_default().push_back(node);
        Ok(ReadingLease {
            id,
            live,
            retired: self.retired.clone(),
        })
    }
    pub fn standing(&mut self, key: &ReadingKey, at: CommitId, tried: &[ReadingId]) -> Standing {
        self.drain();
        self.tick += 1;
        let Some(b) = self.branches.get_mut(&key.branch) else {
            return Standing::Unknown;
        };
        b.used = self.tick;
        let position = b.position_of(at);
        let mut compare = Standing::Unknown;
        for &node in b.candidates(key) {
            let Some(n) = b.nodes.get(&node) else {
                continue;
            };
            let id = ReadingId {
                branch: key.branch,
                node,
                generation: n.generation,
            };
            if tried.contains(&id) {
                continue;
            }
            if !n.suspect
                && (n.basis == at
                    || position.is_some_and(|p| {
                        n.spans
                            .iter()
                            .any(|&(start, end)| start <= p && end.is_none_or(|last| p <= last))
                    }))
            {
                return Standing::Current(id);
            }
            if matches!(compare, Standing::Unknown) {
                let reads = match (position, n.tracked) {
                    (Some(p), Some(first)) if p >= first && b.retains(first) => n.frontier.clone(),
                    _ => ReadsToCompare::All,
                };
                compare = Standing::Compare {
                    id,
                    basis: n.basis,
                    reads,
                    token: Compared {
                        revision: n.revision,
                        position: b.position,
                    },
                };
            }
        }
        if let Standing::Compare { id, .. } = &compare {
            b.invalidate_walk_for(id.node);
        }
        compare
    }
    pub fn confirm(&mut self, id: ReadingId, at: CommitId, token: Compared) -> bool {
        let Some(b) = self.branches.get_mut(&id.branch) else {
            return false;
        };
        let pos = b.position_of(at);
        let Some(n) = b.nodes.get_mut(&id.node) else {
            return false;
        };
        if n.generation != id.generation
            || n.revision != token.revision
            || b.position != token.position
            || !n.live.load(Ordering::Acquire)
        {
            return false;
        }
        if let Some(position) = pos {
            let attach = at == b.head && n.tracked.is_none() && n.signal != id.node;
            n.confirmed(position, (at == b.head).then_some(at));
            b.invalidate_walk_for(id.node);
            if attach && b.relink(id.node, true).is_err() {
                self.discard(&id.branch);
                return false;
            }
        }
        true
    }
    pub fn refute(&mut self, id: ReadingId, at: CommitId, token: Compared) {
        if let Some(b) = self.branches.get_mut(&id.branch)
            && b.head == at
            && b.position == token.position
            && let Some(n) = b.nodes.get_mut(&id.node)
            && n.generation == id.generation
            && n.revision == token.revision
        {
            let detach = n.tracked.take().is_some();
            n.frontier = ReadsToCompare::All;
            n.revision += 1;
            if detach && b.relink(id.node, false).is_err() {
                self.discard(&id.branch);
            }
        }
    }
    pub fn ancestors(&self, key: &ReadingKey, view: &ReadView) -> Vec<Candidate> {
        let mut found = Vec::new();
        let mut branch = key.branch;
        while let Some(&(parent, tip)) = self.parents.get(&branch) {
            branch = parent;
            let Some(b) = self.branches.get(&branch) else {
                continue;
            };
            let Some(variants) = b.by_audience.get(&key.audience_key()) else {
                continue;
            };
            for &node in variants {
                if let Some(n) = b.nodes.get(&node)
                    && n.live.load(Ordering::Acquire)
                    && (n.basis == tip
                        || matches!(
                            view.root.graph.advance(tip, n.basis),
                            Ok((worth_merge::MergeAdvance::UpToDate, _))
                        ))
                {
                    found.push(Candidate {
                        id: ReadingId {
                            branch,
                            node,
                            generation: n.generation,
                        },
                        at: n.basis,
                        posture: n.key.posture,
                    });
                }
            }
        }
        found
    }
}
impl ReadingId {
    pub fn branch(self) -> BranchId {
        self.branch
    }
}
