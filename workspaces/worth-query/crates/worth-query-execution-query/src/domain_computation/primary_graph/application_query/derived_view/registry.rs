use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use super::publication::PreparedViewTransition;

const MAXIMUM_REGISTERED_VIEWS: usize = 64;
mod certification;
pub mod index_directory;
mod managed_index;
mod managed_source;
mod predicate;
pub use managed_source::transition_target::TransitionTargetSourcesGuard;
pub use predicate::PredicateNoticeDisposition;
pub use predicate::PredicateRegistration;
pub use predicate::{mark_prepared_predicates_unavailable, route_prepared_predicates};
pub use predicate::{
    PredicatePreparationFactory, PredicatePreparationOwner, PredicatePreparationRetirement,
    PredicateWorld, PreparedPredicateNotices, PreparedPredicatePublication, SourcePredicateAxis,
};

pub trait RegisteredManagedIndex: Send + Sync {
    fn dispose(&self);
}

pub trait RegisteredDerivedView: Send + Sync {
    fn dispose(&self);
    fn belongs_to(&self, basis: &super::publication::ViewPublicationBasis<'_>) -> bool;
    fn warm_at(&self, before: &worth_runtime_world::facade::CompositeCommitIdentity) -> bool;
    fn prepare_transition(
        &self,
        before: &worth_runtime_world::facade::CompositeCommitIdentity,
        changes: &[super::publication::ViewChange],
        maximum_work_units: usize,
    ) -> Option<PreparedViewTransition>;
    fn apply_transition(
        &self,
        prepared: Option<PreparedViewTransition>,
        after: &worth_runtime_world::facade::CompositeCommitIdentity,
    );
}

pub struct PreparedManagedViewPublication {
    views: Vec<(
        Arc<dyn RegisteredDerivedView>,
        Option<PreparedViewTransition>,
    )>,
}

impl PreparedManagedViewPublication {
    pub fn apply(self, after: &worth_runtime_world::facade::CompositeCommitIdentity) {
        for (view, prepared) in self.views {
            view.apply_transition(prepared, after);
        }
    }

    pub fn apply_cold(self, after: &worth_runtime_world::facade::CompositeCommitIdentity) {
        for (view, _) in self.views {
            view.apply_transition(None, after);
        }
    }
}

#[derive(Default)]
struct RegistryState {
    source_branches:
        BTreeMap<worth_relational::facade::history::BranchId, managed_source::SourceBranchSlot>,
    next_id: u64,
    views: BTreeMap<u64, Weak<dyn RegisteredDerivedView>>,
    indexes: index_directory::ManagedIndexDirectory,
}

impl RegistryState {
    fn registration_count(&self) -> usize {
        self.views.len() + self.indexes.len()
    }
}

#[derive(Default)]
pub struct ManagedDerivedViewRegistry {
    state: Mutex<RegistryState>,
    native_runtime: Option<u64>,
    sources: Arc<super::super::managed_index::ManagedSourceInstallation>,
    initialization: Mutex<Weak<managed_source::initialization::InitializationSession>>,
    transition_target: Mutex<Weak<managed_source::transition_target::TransitionTargetSources>>,
}

impl ManagedDerivedViewRegistry {
    pub fn with_sources(
        sources: Arc<super::super::managed_index::ManagedSourceInstallation>,
        owner: &worth_relational::facade::branch::RelationalBranchIdentity,
    ) -> Self {
        Self {
            state: Mutex::new(RegistryState::default()),
            native_runtime: Some(owner.runtime_instance_id()),
            sources,
            initialization: Mutex::new(Weak::new()),
            transition_target: Mutex::new(Weak::new()),
        }
    }
    pub fn has_live_views(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .views
            .values()
            .any(|view| view.strong_count() > 0)
    }

    pub fn prepare_publication(
        &self,
        basis: super::publication::ViewPublicationBasis<'_>,
        changes: &[super::publication::ViewChange],
        maximum_work_units: usize,
    ) -> PreparedManagedViewPublication {
        let views = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .views
            .values()
            .filter_map(Weak::upgrade)
            .filter(|view| view.belongs_to(&basis))
            .collect::<Vec<_>>();
        let mut remaining = maximum_work_units;
        let mut prepared = Vec::with_capacity(views.len());
        for view in views {
            let plan = if remaining == 0 {
                None
            } else if !view.warm_at(basis.before) {
                remaining -= 1;
                None
            } else {
                let plan = view.prepare_transition(basis.before, changes, remaining - 1);
                if plan.is_none() {
                    remaining = 0;
                }
                plan
            };
            if let Some(plan) = &plan {
                remaining = remaining.saturating_sub(plan.work_units.saturating_add(1));
            }
            prepared.push((view, plan));
        }
        PreparedManagedViewPublication { views: prepared }
    }

    pub fn register(self: &Arc<Self>, view: &Arc<dyn RegisteredDerivedView>) -> Option<u64> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.views.retain(|_, view| view.strong_count() > 0);
        let result = (|| {
            if state.registration_count() >= MAXIMUM_REGISTERED_VIEWS {
                return None;
            }
            let id = state.next_id.checked_add(1)?;
            state.next_id = id;
            state.views.insert(id, Arc::downgrade(view));
            Some(id)
        })();
        let empty = state
            .views
            .is_empty()
            .then(|| std::mem::take(&mut state.views));
        drop(state);
        drop(empty);
        result
    }

    pub fn unregister(&self, id: u64) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.views.remove(&id);
        let removed_index = state.indexes.remove(id);
        let empty = state
            .views
            .is_empty()
            .then(|| std::mem::take(&mut state.views));
        drop(state);
        drop(removed_index);
        drop(empty);
    }

    pub fn dispose(&self) {
        worth_execution::run_with_execution_stack(|| self.dispose_on_execution_stack())
    }

    #[inline(never)]
    fn dispose_on_execution_stack(&self) {
        let (views, indexes, source_branches) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                std::mem::take(&mut state.views),
                std::mem::take(&mut state.indexes),
                std::mem::take(&mut state.source_branches),
            )
        };
        // Move the real containers out. No upgrade, disposal, final owner drop
        // or scratch collection allocation runs while holding the registry.
        for (_, view) in views {
            if let Some(view) = view.upgrade() {
                view.dispose();
            }
        }
        indexes.dispose();
        self.sources.dispose_predicates();
        drop(source_branches);
    }
}

impl Drop for ManagedDerivedViewRegistry {
    fn drop(&mut self) {
        self.dispose();
    }
}

mod court_doors_for_test {
    use super::*;

    impl ManagedDerivedViewRegistry {
        #[doc(hidden)]
        pub fn prepare_publication_for_test(
            &self,
            basis: super::super::publication::ViewPublicationBasis<'_>,
            changes: &[super::super::publication::ViewChange],
            maximum_work_units: usize,
        ) -> PreparedManagedViewPublication {
            Self::prepare_publication(self, basis, changes, maximum_work_units)
        }
    }

    impl<'a> worth_query_execution_lineage::facade::ports::ManagedViewPublicationRequestPort<'a>
        for super::super::publication::ViewPublicationBasis<'a>
    {
        type Change = super::super::publication::ViewChange;
        type Prepared = PreparedManagedViewPublication;

        fn prepare_on_managed_views(
            self,
            port: &dyn worth_query_execution_lineage::facade::ports::ManagedDerivedViewPort,
            changes: &[Self::Change],
            maximum_work_units: usize,
        ) -> Self::Prepared {
            port.as_any()
                .downcast_ref::<ManagedDerivedViewRegistry>()
                .expect("primary graph carries ManagedDerivedViewRegistry")
                .prepare_publication_for_test(self, changes, maximum_work_units)
        }
    }
}
