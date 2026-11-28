use std::collections::BTreeSet;
use std::sync::Arc;

use worth_runtime_world::facade::CompositeCommitIdentity;

use crate::domain_computation::primary_graph::application_query::derived_view::scope::subscriptions;

use super::{
    verify_observation, ManagedDerivedViewState, ViewDependency, WorthQueryManagedDerivedValue,
    WorthQueryManagedDerivedViewDenial, WorthQueryManagedDerivedViewKey,
};

impl<Value> ManagedDerivedViewState<Value>
where
    Value: WorthQueryManagedDerivedValue,
{
    pub(crate) fn requires_entry_refresh(
        &self,
        key: &WorthQueryManagedDerivedViewKey,
        commit: &CompositeCommitIdentity,
    ) -> Result<(), WorthQueryManagedDerivedViewDenial> {
        let retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        verify_observation(&retained, commit)?;
        if retained
            .entries
            .get(key)
            .is_some_and(|entry| !retained.entry_current(entry))
        {
            Ok(())
        } else {
            Err(WorthQueryManagedDerivedViewDenial::EntryRefreshRequired)
        }
    }

    pub(crate) fn refresh_entry(
        &self,
        key: &WorthQueryManagedDerivedViewKey,
        value: Value,
        dependencies: BTreeSet<ViewDependency>,
        commit: &CompositeCommitIdentity,
    ) -> Result<Arc<Value>, WorthQueryManagedDerivedViewDenial> {
        let mut retained = self
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        verify_observation(&retained, commit)?;
        if !retained
            .entries
            .get(key)
            .is_some_and(|entry| !retained.entry_current(entry))
        {
            return Err(WorthQueryManagedDerivedViewDenial::EntryRefreshRequired);
        }
        if retained.revision == u64::MAX {
            retained.revision_exhausted = true;
            retained.cold = true;
            return Err(WorthQueryManagedDerivedViewDenial::ViewRevisionExhausted);
        }
        if dependencies.is_empty() {
            return Err(WorthQueryManagedDerivedViewDenial::IncompleteDependencies);
        }
        let Some(old) = retained.entries.get(key) else {
            return Err(WorthQueryManagedDerivedViewDenial::IncompleteDependencies);
        };
        let old_charge = super::storage_quote::entry_quote::<WorthQueryManagedDerivedViewKey, Value>(
            old.recipe.retained_output().as_ref(),
            &old.dependencies,
        )?;
        let scopes = subscriptions(&dependencies);
        let scope_growth = retained
            .recipe
            .as_ref()
            .ok_or(WorthQueryManagedDerivedViewDenial::IncompleteDependencies)?
            .scope_interning_growth(&scopes)
            .ok_or(WorthQueryManagedDerivedViewDenial::RetainedBytesExceeded)?;
        let super::ViewState {
            recipe,
            entries,
            charged_bytes,
            ..
        } = &mut *retained;
        let entry = entries.get_mut(key).expect("checked retained entry");
        let pending = entry.recipe.prepare_output(value);
        let new_charge = super::storage_quote::entry_quote::<WorthQueryManagedDerivedViewKey, Value>(
            pending.selected_output(),
            &dependencies,
        )?;
        let required = charged_bytes
            .checked_sub(old_charge)
            .ok_or(WorthQueryManagedDerivedViewDenial::IncompleteDependencies)?
            .checked_add(new_charge)
            .and_then(|bytes| bytes.checked_add(scope_growth))
            .ok_or(WorthQueryManagedDerivedViewDenial::RetainedBytesExceeded)?;
        if self.limits.rejects_bytes(required) {
            return Err(WorthQueryManagedDerivedViewDenial::RetainedBytesExceeded);
        }
        let settled = recipe
            .as_mut()
            .ok_or(WorthQueryManagedDerivedViewDenial::IncompleteDependencies)?
            .settle(pending, scopes);
        let value = match settled {
            Ok(value) => value,
            Err(error) => {
                retained.cold = true;
                retained.advance_revision();
                return Err(super::image::recipe_denial(error));
            }
        };
        entry.dependencies = dependencies;
        retained.charged_bytes = required;
        retained.advance_revision();
        Ok(value)
    }
}
