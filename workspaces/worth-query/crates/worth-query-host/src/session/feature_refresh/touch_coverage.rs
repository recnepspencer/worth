//! Verify gesture hints and lower exact commit touches to feature keys.
use std::collections::BTreeMap;
use worth_query_execution::facade::primary_graph::RecordStructuralChange;

use super::*;

pub(super) struct CoveredEdit<Key> {
    pub(super) edited: BTreeSet<Key>,
    pub(super) births: BTreeSet<Key>,
    pub(super) retired: BTreeSet<Key>,
    pub(super) links_before: WorthQueryFeatureLinks<Key>,
}

impl<S, P, F> FeatureRefresh<'_, '_, S, P, F>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
    F: WorthQueryFeatureRefresh<S, Refresh: WorthQuerySessionIntent<S>>,
    FeatureKeyValue<S, F>: Ord + Clone + Send + Sync,
    OutputValue<S, F>: PartialEq + Send + Sync + 'static,
{
    pub(super) fn cover_edit<Intent: WorthQuerySessionIntent<S>>(
        &self,
        after: &WorthQuerySessionSnapshot<'_, '_, S, P>,
        before: &WorthQuerySessionSnapshot<'_, '_, S, P>,
        hints: &BTreeSet<FeatureKeyValue<S, F>>,
        mut links_before: WorthQueryFeatureLinks<FeatureKeyValue<S, F>>,
        commit: &Committed<S, Intent>,
    ) -> Result<CoveredEdit<FeatureKeyValue<S, F>>, Denial<S, F, Intent>> {
        use WorthQueryFeatureRefreshDenial as Refused;
        if after.selected_commit()
            != commit
                .receipt()
                .committed_product_publication()
                .composite_commit()
        {
            return Err(Refused::IncompleteTouchCoverage);
        }
        let changes = commit.receipt().committed_changes();
        let touched = self
            .fork
            .home
            .graph_runtime()
            .feature_edit_touches::<F>(before.observation.relational_commit_id(), changes)
            .ok_or(Refused::IncompleteTouchCoverage)?;
        let mut hinted = consumers_of(&links_before, hints);
        hinted.extend(hints.iter().cloned());
        let mut hinted_after = Self::links(after, &hinted).map_err(Refused::Links)?;
        if let Some(unknown) = hints
            .iter()
            .find(|key| !links_before.contains(key) && !hinted_after.contains(key))
        {
            return Err(Refused::UnknownFeature(unknown.clone()));
        }
        let lifecycle = changes.entity_changes().collect::<BTreeMap<_, _>>();
        let mut edited = BTreeSet::new();
        let mut births = BTreeSet::new();
        let mut retired = BTreeSet::new();
        for id in touched {
            let change = lifecycle.get(&id);
            if change != Some(&RecordStructuralChange::Created)
                && links_before.observed_key(id).is_none()
                && let Some(key) = hinted_after.observed_key(id)
            {
                links_before.absorb(
                    &Self::links(before, &BTreeSet::from([key.clone()])).map_err(Refused::Links)?,
                );
            }
            if change != Some(&RecordStructuralChange::Deleted)
                && hinted_after.observed_key(id).is_none()
                && let Some(key) = links_before.observed_key(id)
            {
                hinted_after.absorb(
                    &Self::links(after, &BTreeSet::from([key.clone()])).map_err(Refused::Links)?,
                );
            }
            match (
                change,
                links_before.observed_key(id),
                hinted_after.observed_key(id),
            ) {
                (Some(RecordStructuralChange::Created), _, Some(key)) => {
                    births.insert(key.clone());
                    edited.insert(key.clone());
                }
                (Some(RecordStructuralChange::Deleted), Some(key), _) => {
                    retired.insert(key.clone());
                    edited.insert(key.clone());
                }
                (_, Some(old), Some(new)) => edited.extend([old.clone(), new.clone()]),
                _ => return Err(Refused::IncompleteTouchCoverage),
            }
        }
        links_before.absorb(&Self::links(before, &edited).map_err(Refused::Links)?);
        Ok(CoveredEdit {
            edited,
            births,
            retired,
            links_before,
        })
    }
}
