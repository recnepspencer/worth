//! Causal inspection of one commit. Only disclosed program fields enter
//! the answer. Neither graph slot numbers nor stamps, directory keys,
//! range bounds or raw range cardinalities leave this view.

mod emissions;
mod explanation;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU64;

use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, ExecutionBudget, ExecutionRequestPolicy,
};

use worth_authz::Disclosure;
use worth_id::{CommitSeq, EntityId, SchemaAspectId, Stamp, TableId};
use worth_signal::{CausalBudget, NodeId, Reading};

use super::{DisclosedLookup, ReadView};
use crate::derived::{signal, DerivedState};
use crate::rows::{RowKey, PRESENCE};
use crate::Error;

type StoredCell<F = SchemaAspectId> = (EntityId, F);
type Memos = BTreeMap<StoredCell, BTreeSet<(StoredCell, bool)>>;
type Reads = BTreeMap<RowKey, BTreeSet<(RowKey, bool)>>;
type Downstream<F> = BTreeSet<(usize, StoredCell<F>)>;

/// The aspect being read and the caller's field coordinates. A formula
/// source and its evaluated value can name the same field. Project only
/// disclosed aspects, before deduplication and either budget cutoff.
pub struct CausalField<'a, F> {
    memos: Memos,
    aspect: SchemaAspectId,
    project: &'a dyn Fn(TableId, SchemaAspectId) -> Option<F>,
}

impl<'a, F> CausalField<'a, F> {
    pub fn new(
        aspect: SchemaAspectId,
        project: &'a dyn Fn(TableId, SchemaAspectId) -> Option<F>,
    ) -> Self {
        Self {
            aspect,
            project,
            memos: Memos::new(),
        }
    }

    /// Recorded outputs of the caller's valid durable readings.
    pub fn with_memos(mut self, memos: Memos) -> Self {
        self.memos = memos;
        self
    }
}

impl From<SchemaAspectId> for CausalField<'_, SchemaAspectId> {
    fn from(aspect: SchemaAspectId) -> Self {
        Self::new(aspect, &|_, id| Some(id))
    }
}

/// A breadth-first explanation. Each edge goes from an output to a
/// dependency. Shared inputs appear once, under their first reader.
/// The requested root does not consume the dependency budget.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DerivedCauseTree<F = SchemaAspectId> {
    pub root: StoredCell<F>,
    /// Latest disclosed changes of authored leaves in a persisted explanation.
    pub commits: Vec<(StoredCell<F>, worth_id::CommitId)>,
    pub edges: Vec<(StoredCell<F>, StoredCell<F>)>,
    pub truncated: bool,
}

impl<F: Copy + Ord> DerivedCauseTree<F> {
    fn walk<N: Copy + Ord>(
        root: StoredCell<F>,
        node: N,
        budget: CausalBudget,
        mut dependencies: impl FnMut(N) -> Result<BTreeMap<StoredCell<F>, Option<N>>, Error>,
    ) -> Result<Self, Error> {
        let mut tree = DerivedCauseTree {
            root,
            commits: Vec::new(),
            edges: Vec::new(),
            truncated: false,
        };
        let mut queue = VecDeque::from([(root, node, 0)]);
        let mut seen = BTreeSet::from([root]);
        let mut scheduled = BTreeSet::from([node]);
        while let Some((output, reader, depth)) = queue.pop_front() {
            for (input, upstream) in dependencies(reader)? {
                if seen.insert(input) {
                    if depth >= budget.max_depth || tree.edges.len() >= budget.max_nodes {
                        tree.truncated = true;
                        return Ok(tree);
                    }
                    tree.edges.push((output, input));
                }
                // A projected row read can precede a read of the same
                // field's producer. Only the latter schedules a walk.
                if let Some(node) = upstream
                    && depth < budget.max_depth
                    && scheduled.insert(node)
                {
                    queue.push_back((input, node, depth + 1));
                }
            }
        }
        Ok(tree)
    }
}

/// Downstream outputs in distance and field order. Invariants are
/// static declarations over the subject and returned outputs only.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImpactReport<F = SchemaAspectId> {
    pub derived: Vec<StoredCell<F>>,
    pub invariants: Vec<&'static str>,
    pub truncated: bool,
}

impl ReadView {
    /// The derived graph every causal read of this pin answers from.
    fn causal_state(&self) -> Result<std::sync::Arc<DerivedState>, Error> {
        self.selected.graph(|| self.open_graph())
    }

    /// A retained snapshot has its own graph. On a cold head use the
    /// checkpoint's parts. History or replay can leave unsettled nodes;
    /// settle those on a private fork, never publishing a change.
    /// Gates placed under other classes than the program's are rebuilt
    /// first, and the graph with them, as a commit would rebuild them.
    fn open_graph(&self) -> Result<DerivedState, Error> {
        let gated = crate::naming::gated(&self.schema, self.rows())?;
        let rows = gated.as_ref().unwrap_or(self.rows());
        let mut state = match (&self.selected.snapshot.derived, &gated) {
            (_, Some(rows)) => DerivedState::rebuilt(&self.schema, rows)?,
            (Some(state), None) => state.clone(),
            (None, None) => {
                self.root
                    .derived
                    .state_at(&self.schema, self.branch, self.commit(), rows)?
            }
        };
        if state.graph.has_marked() {
            // At most one frontier evaluation, one completed pull and
            // one blocking push per live node in eager settlement; staged
            // waves settle at least one node per pass across up to n passes.
            // Keyed children join the walk as it goes, so nothing counts it.
            let n = worth_id::usize_to_u64(state.graph.len());
            let keyed = (self.schema.derived().iter()).any(|decl| decl.has_children());
            let units = if keyed {
                None
            } else if self.schema.staged_indexes() {
                n.checked_mul(n.saturating_add(1))
                    .map(|v| (v / 2).max(n.saturating_mul(3)))
            } else {
                n.checked_mul(3)
            };
            // A walk too large to count is bounded by nothing but itself.
            let budget = units
                .and_then(NonZeroU64::new)
                .map_or(unbounded_budget(), |units| {
                    ExecutionBudget::bounded(units, NonZeroU64::MAX)
                });
            let work = issue_root_work(
                ExecutionRequestPolicy::Serial,
                budget,
                uncancellable_token(),
            );
            if self.schema.staged_indexes() {
                while state.graph.has_marked() {
                    let settled = state.settle_view_stage(
                        &self.schema,
                        (rows, &self.selected.snapshot.indexes),
                        &work,
                    )?;
                    // The rows stand, so only the nodes of children are new.
                    let last = state.graph.revision();
                    let next = CommitSeq::new(last.seq().get().saturating_add(1));
                    let stamp = Stamp::new(last.epoch(), next);
                    state.reconcile_children(&self.schema, rows, &settled, &mut None, stamp)?;
                }
            } else {
                state.graph.settle_eager(&work).map_err(signal)?;
            }
        }
        Ok(state)
    }

    fn disclosed_key(
        &self,
        (entity, aspect): StoredCell,
        disclosure: &Disclosure<'_>,
    ) -> Result<Option<RowKey>, Error> {
        if aspect == PRESENCE {
            return Ok(None);
        }
        let decl = self.schema.aspect(aspect)?;
        if decl.table() != entity.table() {
            return Ok(None);
        }
        let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)? else {
            return Ok(None);
        };
        Ok(decl
            .observed_by(disclosure, at.row())?
            .then(|| at.key(aspect)))
    }

    fn memo_reads(&self, memos: &Memos, disclosure: &Disclosure<'_>) -> Result<Reads, Error> {
        let mut reads = Reads::new();
        for (&cell, inputs) in memos {
            if self.schema.producer(cell.1).is_some() {
                continue;
            }
            let Some(output) = self.disclosed_key(cell, disclosure)? else {
                continue;
            };
            let visible = reads.entry(output).or_default();
            for &(input, child) in inputs {
                if let Some(key) = self.disclosed_key(input, disclosure)? {
                    visible.insert((key, child));
                }
            }
        }
        Ok(reads)
    }

    /// The disclosed dependencies of a derived field, or none for a
    /// hidden, absent or non-derived subject.
    pub fn why_derived<'a, F: Copy + Ord + 'a>(
        &self,
        entity: EntityId,
        field: impl Into<CausalField<'a, F>>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<F>>, Error> {
        let CausalField {
            aspect,
            project,
            memos,
        } = field.into();
        self.disclose(|disclosure| {
            if !self.schema.emitted(entity.table())
                && self.schema.producer(aspect).is_none()
                && !memos.contains_key(&(entity, aspect))
            {
                return Ok(None);
            }
            let Some(key) = self.disclosed_key((entity, aspect), disclosure)? else {
                return Ok(None);
            };
            let Some(id) = project(entity.table(), aspect) else {
                return Ok(None);
            };
            let root = (entity, id);
            let state = self.causal_state()?;
            state.check_producer(&self.schema, key)?;
            let reads = self.memo_reads(&memos, disclosure)?;
            self.explain_reads(&state, &reads, (root, key), budget, disclosure, project)
        })
    }

    /// What this field can affect at this commit, as the reader sees it.
    pub fn impact<'a, F: Copy + Ord + 'a>(
        &self,
        entity: EntityId,
        field: impl Into<CausalField<'a, F>>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<F>, Error> {
        let CausalField {
            aspect,
            project,
            memos,
        } = field.into();
        self.disclose(|disclosure| {
            let mut report = ImpactReport {
                derived: Vec::new(),
                invariants: Vec::new(),
                truncated: false,
            };
            let Some(key) = self.disclosed_key((entity, aspect), disclosure)? else {
                return Ok(report);
            };
            let mut touched = BTreeSet::new();
            if let Some(id) = project(entity.table(), aspect) {
                touched.insert((entity.table(), id));
            }
            if !self.schema.derived().is_empty() || !memos.is_empty() {
                let (visible, truncated) = self.downstream(
                    key,
                    budget,
                    disclosure,
                    project,
                    &self.memo_reads(&memos, disclosure)?,
                )?;
                report.truncated = truncated;
                for (_, cell) in visible {
                    touched.insert((cell.0.table(), cell.1));
                    report.derived.push(cell);
                }
            }
            report.invariants = self.invariant_names(&touched, project);
            Ok(report)
        })
    }

    fn invariant_names<F: Ord>(
        &self,
        touched: &BTreeSet<(TableId, F)>,
        project: &dyn Fn(TableId, SchemaAspectId) -> Option<F>,
    ) -> Vec<&'static str> {
        let mut names = Vec::new();
        for rule in self.schema.invariants() {
            let reads = |table, aspects: &[SchemaAspectId]| {
                aspects
                    .iter()
                    .any(|a| project(table, *a).is_some_and(|id| touched.contains(&(table, id))))
            };
            let changes = matches!(&rule.input, crate::schema::InvariantInput::Changes { inputs, .. }
                if inputs.watched.iter().chain(&inputs.reads).any(|(table, fields)| reads(*table, fields)));
            if changes
                || reads(rule.table, &rule.reads)
                || rule
                    .follows
                    .iter()
                    .any(|f| f.table().is_some_and(|table| reads(table, &f.reads)))
            {
                names.push(rule.name());
            }
        }
        names.sort_unstable();
        names.dedup();
        names
    }

    // A disclosed reader can feed projected fields even if it has no
    // facade field of its own.
    fn check_readers(
        &self,
        state: &DerivedState,
        key: RowKey,
        disclosure: &Disclosure<'_>,
    ) -> Result<(), Error> {
        for (target, fault) in state.deferred_readers(key) {
            let (decl, entity) = (target.0, target.1);
            let output = self.schema.numbered(decl)?.output();
            if self.disclosed_key((entity, output), disclosure)?.is_some() {
                return Err(Error::Store(fault.clone()));
            }
        }
        Ok(())
    }

    fn downstream<F: Ord>(
        &self,
        key: RowKey,
        budget: CausalBudget,
        disclosure: &Disclosure<'_>,
        project: &dyn Fn(TableId, SchemaAspectId) -> Option<F>,
        reads: &Reads,
    ) -> Result<(Downstream<F>, bool), Error> {
        let state = self.causal_state()?;
        self.check_readers(&state, key, disclosure)?;
        // A graph has at most u32::MAX slots. No smaller raw
        // cut can preserve the visible prefix under hidden fanout.
        // One further layer witnesses a visible depth cutoff.
        let fuel = CausalBudget {
            max_depth: budget.max_depth.saturating_add(1),
            max_nodes: worth_id::u32_to_usize(u32::MAX),
        };
        let mut visible = BTreeSet::new();
        let mut truncated = false;
        let outputs = self.affected(&state, key, reads, disclosure, fuel)?;
        for (output, depth) in outputs {
            // The intermediate can be hidden while its reader is visible.
            if depth <= budget.max_depth {
                self.check_readers(&state, output, disclosure)?;
            }
            let cell = (output.entity(), output.aspect());
            if self.disclosed_key(cell, disclosure)? == Some(output)
                && let Some(field) = project(cell.0.table(), cell.1)
            {
                if depth > budget.max_depth {
                    truncated = true;
                } else {
                    visible.insert((depth, (cell.0, field)));
                    if visible.len() > budget.max_nodes {
                        visible.pop_last();
                        truncated = true;
                    }
                }
            }
        }
        Ok((visible, truncated))
    }
}
