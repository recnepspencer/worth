use super::RootProtectionRegistry;
use crate::physical_runtime::durability::{ProtectedReachSet, ReachWindow};

impl RootProtectionRegistry {
    /// Projects every in-process registration and durable root pin that
    /// reaches `window` into `reach`, through the same counted indexes the
    /// boolean protection queries use, so projection stays bounded by the
    /// retained-root limit.
    pub(in crate::physical_runtime) fn project_reach(
        &self,
        window: ReachWindow,
        reach: &mut ProtectedReachSet,
    ) {
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match window {
                ReachWindow::Roots {
                    first,
                    last,
                    inline_tail,
                } => {
                    state.index_probes = state.index_probes.saturating_add(2);
                    let (visited, protected) =
                        state.roots.find_key(|root| (first..=last).contains(root));
                    let (tail_visited, tail) = match inline_tail {
                        Some(inline_tail) => {
                            let (visited, tail) = state.inline_tails.consult(&inline_tail);
                            (
                                visited,
                                tail.is_some_and(|roots| *roots > 0).then_some(inline_tail),
                            )
                        }
                        None => (0, None),
                    };
                    state.examined_entries = state
                        .examined_entries
                        .saturating_add(visited)
                        .saturating_add(tail_visited);
                    if let Some(root) = protected {
                        reach.protect_root(root);
                    }
                    if let Some((segment, generation)) = tail {
                        reach.protect_inline_tail(segment, generation);
                    }
                }
                ReachWindow::RootsAtOrBelow(generation) => {
                    state.index_probes = state.index_probes.saturating_add(1);
                    let (visited, witness) = state.roots.find_key(|root| *root <= generation);
                    state.examined_entries = state.examined_entries.saturating_add(visited);
                    if let Some(root) = witness {
                        reach.protect_root(root);
                    }
                }
            }
        }
        // Pins are a leaf lock, consulted after the registration lock.
        self.pins.project_reach(window, reach);
    }
}

impl RootProtectionRegistry {
    /// Whether any in-process registration reads a root in `first..=last`.
    /// Durable pins are not consulted: checkpoint writes every pinned root.
    pub(in crate::physical_runtime) fn registration_between(&self, first: u64, last: u64) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.index_probes = state.index_probes.saturating_add(1);
        let (visited, protected) = state.roots.find_key(|root| (first..=last).contains(root));
        state.examined_entries = state.examined_entries.saturating_add(visited);
        protected.is_some()
    }
}
