use worth_runtime_world::facade::CompositeCommitIdentity;

use super::{ManagedDerivedViewState, WorthQueryManagedDerivedValue};
use crate::domain_computation::primary_graph::application_query::derived_view::{
    publication::{PreparedViewTransition, ViewChange},
    registry::RegisteredDerivedView,
    scope::changed_region,
    ViewPublicationBasis,
};

impl<Value> ManagedDerivedViewState<Value>
where
    Value: WorthQueryManagedDerivedValue,
{
    fn warm_at(&self, before: &CompositeCommitIdentity) -> bool {
        let retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        !retained.disposed
            && !retained.revision_exhausted
            && !retained.cold
            && &retained.current_commit == before
    }

    fn prepare_transition(
        &self,
        before: &CompositeCommitIdentity,
        changes: &[ViewChange],
        maximum_work_units: usize,
    ) -> Option<PreparedViewTransition> {
        let retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if retained.disposed
            || retained.revision_exhausted
            || retained.cold
            || &retained.current_commit != before
        {
            return None;
        }
        let (targets, work_units) = retained
            .recipe
            .as_ref()?
            .prepare(changes.iter().map(changed_region), maximum_work_units)
            .ok()?;
        Some(PreparedViewTransition {
            before: before.clone(),
            revision: retained.revision,
            work_units,
            targets,
        })
    }

    fn apply_transition(&self, prepared: PreparedViewTransition, after: CompositeCommitIdentity) {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if retained.disposed {
            return;
        }
        let basis_changed =
            retained.current_commit != prepared.before || retained.revision != prepared.revision;
        let membership_invalidated = retained
            .membership_recipe
            .as_ref()
            .is_some_and(|key| prepared.targets.targets(key));
        let cannot_reconcile = self.entry_query.is_none() || self.secondary_entry_query.is_none();
        if basis_changed
            || (membership_invalidated && cannot_reconcile)
            || retained
                .recipe
                .as_mut()
                .is_none_or(|recipe| recipe.apply(prepared.targets).is_err())
        {
            retained.cold = true;
        }
        retained.current_commit = after;
        retained.advance_revision();
    }

    fn advance_cold(&self, after: CompositeCommitIdentity) {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !retained.disposed {
            retained.cold = true;
            retained.current_commit = after;
            retained.advance_revision();
        }
    }
}

impl<Value> RegisteredDerivedView for ManagedDerivedViewState<Value>
where
    Value: WorthQueryManagedDerivedValue,
{
    fn dispose(&self) {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        retained.clear_image();
        retained.disposed = true;
    }

    fn belongs_to(&self, basis: &ViewPublicationBasis<'_>) -> bool {
        &self.branch == basis.relational_branch
            && &self.product_branch == basis.product_branch
            && self.incarnation == basis.incarnation
    }

    fn warm_at(&self, before: &CompositeCommitIdentity) -> bool {
        ManagedDerivedViewState::warm_at(self, before)
    }

    fn prepare_transition(
        &self,
        before: &CompositeCommitIdentity,
        changes: &[ViewChange],
        maximum_work_units: usize,
    ) -> Option<PreparedViewTransition> {
        ManagedDerivedViewState::prepare_transition(self, before, changes, maximum_work_units)
    }

    fn apply_transition(
        &self,
        prepared: Option<PreparedViewTransition>,
        after: &CompositeCommitIdentity,
    ) {
        match prepared {
            Some(plan) => ManagedDerivedViewState::apply_transition(self, plan, after.clone()),
            None => self.advance_cold(after.clone()),
        }
    }
}
