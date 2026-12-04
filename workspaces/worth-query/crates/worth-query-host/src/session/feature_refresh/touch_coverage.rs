//! Check that the candidate's exact native touches are covered by disclosed feature keys.
use super::links::consumers_of;
use super::schedule::FeatureImages;
use super::*;
use worth_query_execution::facade::primary_graph::WorthQueryFeatureLinks;

pub(super) struct CoveredEdit<Key> {
    pub(super) edited: BTreeSet<Key>,
    pub(super) lifecycle: BTreeSet<Key>,
    pub(super) before: WorthQueryFeatureLinks<Key>,
}

impl<S: ApplicationSchema> FeatureImages<'_, '_, '_, S> {
    pub(super) fn cover_edit<F, I>(
        &self,
        hints: &BTreeSet<FeatureKeyValue<S, F>>,
    ) -> Result<CoveredEdit<FeatureKeyValue<S, F>>, Denial<S, F, I>>
    where
        F: WorthQueryFeatureRefresh<S>,
        I: WorthQuerySessionIntent<S>,
        FeatureKeyValue<S, F>: Ord + Clone + Send + Sync,
    {
        use WorthQueryFeatureRefreshDenial as Refused;
        let (touched, lifecycle) = self
            .stage
            .feature_touches::<F>(self.image)
            .ok_or(Refused::IncompleteTouchCoverage)?;
        let mut before = self.links::<F>(false, hints).map_err(Refused::Links)?;
        let mut roots = consumers_of(&before, hints);
        roots.extend(hints.iter().cloned());
        let mut after = self.links::<F>(true, &roots).map_err(Refused::Links)?;
        if let Some(unknown) = hints
            .iter()
            .find(|key| !before.contains(key) && !after.contains(key))
        {
            return Err(Refused::UnknownFeature(unknown.clone()));
        }
        let mut edited = BTreeSet::new();
        let mut births_or_retirements = BTreeSet::new();
        for id in touched {
            if before.observed_key(id).is_none()
                && let Some(key) = after.observed_key(id)
            {
                before.absorb(
                    &self
                        .links::<F>(false, &BTreeSet::from([key.clone()]))
                        .map_err(Refused::Links)?,
                );
            }
            if after.observed_key(id).is_none()
                && let Some(key) = before.observed_key(id)
            {
                after.absorb(
                    &self
                        .links::<F>(true, &BTreeSet::from([key.clone()]))
                        .map_err(Refused::Links)?,
                );
            }
            match (before.observed_key(id), after.observed_key(id)) {
                (Some(old), Some(new)) => edited.extend([old.clone(), new.clone()]),
                (Some(key), None) | (None, Some(key)) if lifecycle.contains(&id) => {
                    births_or_retirements.insert(key.clone());
                    edited.insert(key.clone());
                }
                _ => return Err(Refused::IncompleteTouchCoverage),
            }
        }
        before.absorb(&self.links::<F>(false, &edited).map_err(Refused::Links)?);
        Ok(CoveredEdit {
            edited,
            lifecycle: births_or_retirements,
            before,
        })
    }
}
