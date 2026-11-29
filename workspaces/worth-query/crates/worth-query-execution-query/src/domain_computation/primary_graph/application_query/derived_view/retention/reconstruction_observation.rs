//! Read-only observation of actual retained membership and entry dependencies.
use super::WorthQueryManagedDerivedView;
pub type RetentionObservation = (bool, usize, Vec<String>, Vec<String>);
impl<Query, Value> WorthQueryManagedDerivedView<Query, Value> {
    pub fn reconstruction_retention_for_test(&self) -> RetentionObservation {
        let retained = self
            .state
            .retained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scopes = |key| {
            retained.recipe.as_ref().map_or_else(Vec::new, |recipe| {
                recipe
                    .subscriptions(key)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|scope| format!("{scope:?}"))
                    .collect()
            })
        };
        let mut membership = retained
            .membership_recipe
            .as_ref()
            .map(|key| scopes(key))
            .unwrap_or_default();
        membership.sort();
        let mut entries = retained
            .recipe
            .as_ref()
            .into_iter()
            .flat_map(|recipe| {
                retained.entries.values().flat_map(|entry| {
                    recipe
                        .subscriptions(&entry.recipe)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|scope| format!("{scope:?}"))
                })
            })
            .collect::<Vec<_>>();
        entries.sort();
        (retained.cold, retained.entries.len(), membership, entries)
    }
}
