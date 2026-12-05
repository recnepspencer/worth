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
            let state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match window {
                ReachWindow::Roots {
                    first,
                    last,
                    inline_tail,
                } => {
                    let protected = state.roots.first_in(first..=last);
                    let tail = inline_tail.filter(|tail| {
                        state.inline_tails.get(tail).is_some_and(|roots| *roots > 0)
                    });
                    if let Some(root) = protected {
                        reach.protect_root(root);
                    }
                    if let Some((segment, generation)) = tail {
                        reach.protect_inline_tail(segment, generation);
                    }
                }
                ReachWindow::RootsAtOrBelow(generation) => {
                    let witness = state.roots.first_in(..=generation);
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
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.roots.first_in(first..=last).is_some()
    }

    /// The root generations in `first..=last` an in-process registration
    /// reads, at most the retained-root limit of them. Durable pins are not
    /// consulted: checkpoint writes every pinned root.
    pub(in crate::physical_runtime) fn registered_roots_between(
        &self,
        first: u64,
        last: u64,
    ) -> Vec<u64> {
        if first > last {
            return Vec::new();
        }
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.roots.keys_in(first..=last)
    }
}
