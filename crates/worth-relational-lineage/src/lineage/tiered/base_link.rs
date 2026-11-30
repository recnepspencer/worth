//! The route from a resident naming table to its cold checkpoint base.
use std::fmt;
use std::sync::Arc;

use worth_relational_contracts::internal_port::history::data::coordinates::BranchId;
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;

use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::BranchNamingRoot;

use super::{NamingReadScope, PinnedNamingStore};

/// Where cold naming faults obtain the currently selected checkpoint's store.
///
/// Implementations must NOT retain a strong reference to a checkpoint
/// directory or durable source past close; they resolve it on demand from the
/// runtime's current selection and return it custody-pinned.
pub trait ColdNamingSource: fmt::Debug + Send + Sync {
    fn store(&self) -> Option<PinnedNamingStore>;
}

/// The route from a runtime branch to its cold base in the selected checkpoint.
///
/// Stores strictly `O(1)` metadata: this branch's own name and the already
/// checkpointed root branch it inherits from (`checkpointed_root`). Uncheckpointed
/// fork chains of arbitrary depth never accumulate an ancestor chain, so point
/// lookups and misses probe at most 2 entries (`O(1)` in fork depth).
#[derive(Debug, Clone)]
pub struct NamingBaseLink {
    pub(super) source: Arc<dyn ColdNamingSource>,
    branch: BranchId,
    checkpointed_root: BranchId,
}

impl PartialEq for NamingBaseLink {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source)
            && self.branch == other.branch
            && self.checkpointed_root == other.checkpointed_root
    }
}

impl Eq for NamingBaseLink {}

impl NamingBaseLink {
    pub fn new(source: Arc<dyn ColdNamingSource>, branch: BranchId) -> Self {
        Self {
            source,
            checkpointed_root: branch.clone(),
            branch,
        }
    }

    /// A route for a fork of this branch, collapsing any uncheckpointed
    /// ancestor directly to the already-checkpointed root (`O(1)` in fork depth).
    pub fn forked(&self, child: BranchId) -> Self {
        let checkpointed_root = if self.branch != self.checkpointed_root
            && self
                .source
                .store()
                .is_some_and(|store| store.state().root(&self.branch).is_some())
        {
            self.branch.clone()
        } else {
            self.checkpointed_root.clone()
        };
        Self {
            source: self.source.clone(),
            branch: child,
            checkpointed_root,
        }
    }

    pub(crate) fn checkpointed_root(&self) -> &BranchId {
        &self.checkpointed_root
    }

    /// Rebinds this link onto `source` and optionally updates its
    /// `checkpointed_root` (used on detached runtime forks and on checkpoint
    /// acknowledgement for uncheckpointed/dirty descendants).
    pub fn rebind_source(
        &self,
        source: Arc<dyn ColdNamingSource>,
        checkpointed_root: Option<&BranchId>,
    ) -> Self {
        Self {
            source,
            branch: self.branch.clone(),
            checkpointed_root: checkpointed_root
                .cloned()
                .unwrap_or_else(|| self.checkpointed_root.clone()),
        }
    }

    /// Resolves this branch's root in `store`, falling back directly to the
    /// resolved `checkpointed_root` (`O(1)` probes regardless of fork depth).
    pub fn root_in<'a>(&self, store: &'a ColdNamingStore) -> Option<&'a BranchNamingRoot> {
        let state = store.state();
        if self.branch == self.checkpointed_root {
            state.root(&self.checkpointed_root)
        } else {
            state
                .root(&self.branch)
                .or_else(|| state.root(&self.checkpointed_root))
        }
    }

    /// The selected store (custody-pinned) and the first root along the fork chain.
    ///
    /// Complexity: O(chain * log branches).
    pub fn resolve(&self) -> Result<(PinnedNamingStore, Option<BranchNamingRoot>), Cause> {
        let store = self.source.store().ok_or(Cause::SourceUnavailable)?;
        let root = self.root_in(&store).cloned();
        Ok((store, root))
    }

    /// The base value of row `key`, faulting at most one page (plus chunks).
    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Cause> {
        let store = self.source.store().ok_or(Cause::SourceUnavailable)?;
        match self.root_in(&store) {
            Some(root) => store.get_root(root, key),
            None => Ok(None),
        }
    }

    pub(super) fn get_in(
        &self,
        key: &[u8],
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<Vec<u8>>, Cause> {
        let store = self.source.store().ok_or(Cause::SourceUnavailable)?;
        match self.root_in(&store) {
            Some(root) => {
                store.get_root_with(root, key, |work, bytes| scope.admit_fault(work, bytes))
            }
            None => Ok(None),
        }
    }

    /// Visits the base rows starting with `prefix`, ascending.
    pub fn scan(
        &self,
        prefix: &[u8],
        visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        let store = self.source.store().ok_or(Cause::SourceUnavailable)?;
        self.scan_in(&store, prefix, visit)
    }

    /// Visits the base rows starting with `prefix` inside a specific pinned `store`.
    pub fn scan_in(
        &self,
        store: &ColdNamingStore,
        prefix: &[u8],
        visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        match self.root_in(store) {
            Some(root) => store.scan_root(root, prefix, visit),
            None => Ok(()),
        }
    }

    pub fn source(&self) -> &Arc<dyn ColdNamingSource> {
        &self.source
    }
}
