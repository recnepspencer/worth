use super::PredicatePreparationOwner;
use crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;

/// Carries retired predicate custody and subscriber notifications out of publication gates.
#[must_use]
#[derive(Default)]
pub struct PredicatePreparationRetirement {
    owner: Option<PredicatePreparationOwner>,
    wakes: BridgeLivePublicationWakes,
}

impl PredicatePreparationRetirement {
    pub(crate) fn retain_wakes(&mut self, wakes: BridgeLivePublicationWakes) {
        self.wakes.extend(wakes);
    }

    /// Transfer notifications to the caller's branch guard even on unwind.
    pub fn in_branch<R>(
        coordination: &WorthQueryApplicationBranchCommitCoordination<'_>,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        struct ScopedRetirement<'a, 'lane> {
            retirement: PredicatePreparationRetirement,
            coordination: &'a WorthQueryApplicationBranchCommitCoordination<'lane>,
        }
        impl Drop for ScopedRetirement<'_, '_> {
            fn drop(&mut self) {
                self.coordination
                    .defer_publication_wakes(std::mem::take(&mut self.retirement.wakes));
            }
        }
        let mut scoped = ScopedRetirement {
            retirement: Self::default(),
            coordination,
        };
        run(&mut scoped.retirement)
    }

    pub fn retire(&mut self, owner: &mut Option<PredicatePreparationOwner>) {
        if owner.is_some() {
            assert!(
                self.owner.is_none(),
                "one operation retires one actual predicate preparation"
            );
            self.owner = owner.take();
        }
    }
}

impl Drop for PredicatePreparationRetirement {
    fn drop(&mut self) {
        drop(self.owner.take());
        std::mem::take(&mut self.wakes).wake();
    }
}
