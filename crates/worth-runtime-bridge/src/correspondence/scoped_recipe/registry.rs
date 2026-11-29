//! Process-local graphs are disposable entries of the installed Bridge custody.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use worth_relational::facade::{history::BranchId, publication::CommitTouchPublication};
use worth_signal::facade::SignalError;

use crate::facade::RuntimeBridge;

use super::{relational_scope::changed_regions, BridgeScopedRecipe, RecipeGraph, INPUT};

type ScopedGraph = Arc<Mutex<RecipeGraph>>;

#[derive(Default)]
pub(crate) struct ScopedRecipeRegistry(Mutex<RecipeEntries>);

#[derive(Default)]
struct RecipeEntries {
    next: u64,
    branches: BTreeMap<BranchId, BTreeMap<u64, ScopedGraph>>,
}

/// A branch's process-local recipe attachment. It cannot keep the Home alive.
#[derive(Clone)]
pub struct BridgeScopedRecipeOwner {
    registry: Weak<ScopedRecipeRegistry>,
    branch: BranchId,
}

pub(super) struct RecipeRegistration {
    owner: BridgeScopedRecipeOwner,
    id: u64,
}

impl RuntimeBridge {
    pub fn scoped_recipe_owner(
        &self,
        branch: &BranchId,
    ) -> Result<BridgeScopedRecipeOwner, crate::facade::BridgeLiveTouchDenial> {
        let recipes = self.signal_runtime_custody.scoped_recipes();
        let source = self
            .relational_source()
            .ok_or(crate::facade::BridgeLiveTouchDenial::RelationalSourceUnavailable)?;
        source
            .with_commit_touches(|feed| self.live_subscriptions.attach_touch_feed(&feed, recipes));
        Ok(BridgeScopedRecipeOwner {
            registry: Arc::downgrade(recipes),
            branch: branch.clone(),
        })
    }
}

impl BridgeScopedRecipeOwner {
    pub fn attach_scoped_recipe(&self) -> Result<BridgeScopedRecipe, SignalError> {
        let registry = self
            .registry
            .upgrade()
            .ok_or_else(|| SignalError::invalid_input("scoped recipe owner stopped"))?;
        let entry = Arc::new(Mutex::new(RecipeGraph::new()?));
        let graph = Arc::downgrade(&entry);
        let mut entries = registry.0.lock().unwrap_or_else(PoisonError::into_inner);
        let id = entries.next;
        entries.next = id
            .checked_add(1)
            .ok_or_else(|| SignalError::invalid_input("scoped recipe identity exhausted"))?;
        entries
            .branches
            .entry(self.branch.clone())
            .or_default()
            .insert(id, entry);
        Ok(BridgeScopedRecipe {
            graph,
            _registration: Some(RecipeRegistration {
                owner: self.clone(),
                id,
            }),
            _standalone: None,
            identity: Arc::new(()),
        })
    }
}

impl ScopedRecipeRegistry {
    pub(crate) fn publish(&self, publication: CommitTouchPublication<'_>) {
        let graphs: Vec<_> = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .branches
            .get(publication.branch())
            .into_iter()
            .flat_map(|entries| entries.values().cloned())
            .collect();
        if graphs.is_empty() {
            return;
        }
        let changes = publication.touches().map(changed_regions);
        for graph in graphs {
            let mut state = graph.lock().unwrap_or_else(PoisonError::into_inner);
            let targets = changes.as_ref().map_or_else(
                || Ok(state.nodes.iter().copied().collect()),
                |changes| {
                    state.graph.scoped_recompute_targets(
                        state.source,
                        INPUT,
                        changes.iter().cloned(),
                        &mut |_| Ok(()),
                    )
                },
            );
            state.usable &= targets
                .and_then(|targets| state.invalidate(targets))
                .is_ok();
        }
    }
}

impl RecipeRegistration {
    pub(super) fn branch(&self) -> &BranchId {
        &self.owner.branch
    }
}

impl Drop for RecipeRegistration {
    fn drop(&mut self) {
        if let Some(registry) = self.owner.registry.upgrade() {
            let mut entries = registry.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(branch) = entries.branches.get_mut(&self.owner.branch) {
                branch.remove(&self.id);
                if branch.is_empty() {
                    entries.branches.remove(&self.owner.branch);
                }
            }
        }
    }
}
