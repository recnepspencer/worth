//! The derived state of every branch head in a root.
//!
//! Fresh, post-checkpoint, and post-undo branch heads share one paged
//! representation (`BranchDerived`): a paged target tree, a `worth-ptree`-backed
//! [`PagedEdgeStore`], and the footprint scheduling index. Every commit walks
//! the exact same `worth-signal` forward cone over `edges` without loading the
//! entire graph into RAM.

use std::collections::BTreeMap;

use worth_id::{BranchId, CommitId, Stamp};
use worth_ptree::{Edit, PTree};

use super::delta::Replacement;
use super::edge_store::PagedEdgeStore;
use super::part::Part;
use super::parts::PartsTree;
use super::persist::{DerivedParts, Settled};
use super::state::{DerivedState, Target};
use super::wave::FootprintIndex;
use crate::pages::{PagedTreeStore, Pages};
use crate::rows::{RowChange, RowKey, RowSpace};
use crate::schema::Schema;
use crate::Error;

/// One branch head's paged derived state.
#[derive(Clone)]
pub struct BranchDerived {
    /// Can WAL replay reconstruct the records needed for implicit replacements?
    /// Archives and replicas can replay from before a live-only rebuild over a
    /// missing non-genesis head, so clones and checkpoints retain the restriction.
    pub(crate) replayable: bool,
    pub(crate) gesture: Option<std::sync::Arc<super::Gesture>>,
    pub(crate) head: CommitId,
    pub(crate) revision: Stamp,
    pub(crate) deferred: bool,
    pub(crate) tree: PartsTree,
    pub(crate) footprints: FootprintIndex,
    pub(crate) edges: PagedEdgeStore,
}

impl BranchDerived {
    pub fn head(&self) -> CommitId {
        self.head
    }

    /// A display needs the actual ranges read, even after an equal output
    /// replaced a producer's dependencies. Read only this target's record.
    pub(crate) fn regions(
        &self,
        target: Target,
    ) -> Result<Option<Vec<std::sync::Arc<crate::regions::RowRegion>>>, Error> {
        let Some(part) = self.tree.get(&target)? else {
            return Ok(None);
        };
        let settled = part.load()?;
        Ok(Some(
            settled
                .reads
                .iter()
                .filter_map(|read| {
                    if let super::recorded::Read::Region { region } = read {
                        Some(region.clone())
                    } else {
                        None
                    }
                })
                .collect(),
        ))
    }

    /// Read one producer answer without hydrating the rest of the head.
    pub(crate) fn emissions(
        &self,
        target: Target,
    ) -> Result<Option<crate::schema::Emissions>, Error> {
        let Some(part) = self.tree.get(&target)? else {
            return Ok(None);
        };
        Ok(part
            .load()?
            .value
            .as_ref()
            .ok()
            .map(|(_, emitted)| emitted.clone()))
    }

    pub(crate) fn empty(head: CommitId, pages: &Pages) -> Self {
        Self {
            replayable: true,
            gesture: None,
            head,
            revision: Stamp::ZERO,
            deferred: false,
            tree: PTree::new(PagedTreeStore::over(pages)),
            footprints: FootprintIndex::new(pages),
            edges: PagedEdgeStore::new(pages),
        }
    }

    pub(crate) fn from_state(
        head: CommitId,
        state: &DerivedState,
        pages: &Pages,
        publish_spills: bool,
    ) -> Result<Self, Error> {
        let mut entries = Vec::new();
        for (target, settled) in state.export().nodes {
            let key = match state.node_of(target).and_then(|node| state.output_of(node)) {
                Some(key) => key,
                None => match state.deferred.get(&target) {
                    Some(held) => match held.output {
                        Some(key) => key,
                        None => return Err(Error::Store(held.fault.clone())),
                    },
                    None => return Err(Error::Corrupt("missing output key")),
                },
            };
            let mut part = settled.ok_or(Error::Corrupt("unsettled derived head"))?;
            if publish_spills {
                part.release_spills();
            }
            entries.push((target, (None, Some((key, part)))));
        }
        let mut derived = Self::empty(head, pages);
        // Staging only retains a full state when the prior head is missing.
        derived.replayable = false;
        derived.footprints = state.footprints.clone();
        derived.deferred = !state.deferred.is_empty();
        derived.apply_replacements(&entries, true, state.revision())?;
        Ok(derived)
    }

    pub(super) fn hydrated(&self, schema: &Schema, rows: &RowSpace) -> Result<DerivedState, Error> {
        let parts = DerivedParts {
            revision: self.revision,
            nodes: self.entries()?,
            child_specs: BTreeMap::new(),
        };
        let mut state = DerivedState::hydrated(schema, rows, &parts)?;
        state.footprints = self.footprints.clone();
        state.settled_head = Some(self.tree.clone());
        Ok(state)
    }

    pub(super) fn entries(&self) -> Result<Vec<(Target, Option<Settled>)>, Error> {
        let mut entries = Vec::with_capacity(self.tree.len());
        self.visit_settled(|target, settled| entries.push((target, Some(settled))))?;
        Ok(entries)
    }

    pub(super) fn visit_settled(&self, mut each: impl FnMut(Target, Settled)) -> Result<(), Error> {
        let mut result = Ok(());
        self.tree.visit_while(.., false, |target, part| {
            result = part.load().map(|settled| each(*target, settled));
            result.is_ok()
        })?;
        result
    }

    pub(super) fn apply_replacements(
        &mut self,
        changes: &[Replacement],
        forward: bool,
        revision: Stamp,
    ) -> Result<(), Error> {
        self.revision = revision;
        if changes.is_empty() {
            return Ok(());
        }
        self.edges.apply_replacements(changes, forward)?;
        self.tree = self
            .tree
            .edit_batch(changes.iter().map(|(target, (before, after))| {
                match if forward { after } else { before } {
                    Some((_, part)) => Edit::Put(*target, Part::new(part.clone())),
                    None => Edit::Remove(*target),
                }
            }))?;
        if self.edges.owners.len() != self.tree.len() {
            return Err(Error::Corrupt("derived producer count"));
        }
        Ok(())
    }

    /// Carry the scheduling index over one commit's `keys` to `rows`.
    pub(crate) fn advance_footprints(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        keys: impl IntoIterator<Item = RowKey>,
        settled: Option<FootprintIndex>,
    ) -> Result<(), Error> {
        match settled {
            Some(index) => self.footprints = index,
            None => {
                self.footprints
                    .sync_keys(schema, rows, keys, None, &|_| Ok(true))?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct DerivedHeads {
    branches: BTreeMap<BranchId, BranchDerived>,
}

impl DerivedHeads {
    pub(super) fn from_entries(
        entries: impl IntoIterator<Item = (BranchId, BranchDerived)>,
    ) -> Self {
        Self {
            branches: entries.into_iter().collect(),
        }
    }

    pub(crate) fn entry(&self, branch: BranchId) -> Option<&BranchDerived> {
        self.branches.get(&branch)
    }

    pub fn entries(&self) -> impl Iterator<Item = (&BranchId, &BranchDerived)> {
        self.branches.iter()
    }

    /// Full derived graph of `branch` at `head`, or rebuilt from `rows`.
    pub(crate) fn state_at(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        rows: &RowSpace,
    ) -> Result<DerivedState, Error> {
        match self.kept_at(schema, branch, head, rows)? {
            Some(state) => Ok(state),
            None => DerivedState::rebuilt(schema, rows),
        }
    }

    /// Skip graph work when the exact head has no deferred or affected targets.
    pub(crate) fn unaffected(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        changes: &[RowChange],
    ) -> Result<bool, Error> {
        match self.entry(branch) {
            Some(entry) if entry.head == head && !entry.deferred => {
                entry.tree.summary().unaffected(schema, changes)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn for_changes(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        rows: (&RowSpace, &RowSpace),
        changes: &[RowChange],
        writers: &[Target],
    ) -> Result<DerivedState, Error> {
        let mut state = match self.entry(branch) {
            Some(entry) if entry.head == head && !entry.deferred => {
                entry.open_for_changes(schema, rows, changes, writers)?
            }
            _ => self.state_at(schema, branch, head, rows.0)?,
        };
        if !writers.is_empty() {
            state.reschedule(schema, rows.0, writers)?;
        }
        Ok(state)
    }

    /// The state of `branch` at `head` when one was kept; never a rebuilt one.
    pub(crate) fn kept_at(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        rows: &RowSpace,
    ) -> Result<Option<DerivedState>, Error> {
        Ok(match self.branches.get(&branch) {
            Some(entry) if entry.head == head => Some(entry.hydrated(schema, rows)?),
            _ => None,
        })
    }

    /// Sets `branch`'s entry to one staged elsewhere, or removes it.
    pub(crate) fn put(&mut self, branch: BranchId, entry: Option<BranchDerived>) {
        match entry {
            Some(entry) => self.branches.insert(branch, entry),
            None => self.branches.remove(&branch),
        };
    }

    /// The heads holding only `branch`'s entry.
    pub(crate) fn only(&self, branch: BranchId) -> Self {
        Self::from_entries(self.entry(branch).cloned().map(|entry| (branch, entry)))
    }
}
