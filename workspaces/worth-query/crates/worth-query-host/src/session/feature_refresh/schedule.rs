//! Resolve a feature schedule from the applied edit and observe each selected refresh.
use std::sync::Arc;

use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationMarkerIdentity, ApplicationStructuredValueBinding,
};
use worth_query_execution::facade::{
    primary_graph::{
        WorthQueryFeatureLinks, WorthQueryFeatureLinksReading, WorthQueryFeatureOutputChange,
        WorthQueryFeatureRefreshSchedule, WorthQuerySessionReading,
    },
    product::WorthQueryProductBranch,
};
use worth_query_publication::facade::host_integration::{
    AuthoredStageDiscoveryContext, AuthoredStageImage,
};

use super::links::{consumers_of, present, relinked};
use super::*;

pub(super) struct FeatureSchedule<K, V> {
    pub(super) order: WorthQueryFeatureRefreshSchedule<K>,
    pub(super) links: WorthQueryFeatureLinks<K>,
    pub(super) roots: BTreeSet<K>,
    pub(super) refreshed: Vec<K>,
    pub(super) pending: Option<(K, Option<Arc<V>>)>,
}

pub(super) struct FeatureImages<'a, 'run, 'phase, S: ApplicationSchema> {
    pub(super) stage: &'a AuthoredStageDiscoveryContext<'a, 'run, 'phase, S>,
    pub(super) image: AuthoredStageImage<'a>,
    pub(super) branch: WorthQueryProductBranch,
    pub(super) principal: &'a WorthQueryAuthenticatedExternalPrincipal<S>,
    pub(super) scope: &'a WorthQueryRequestScope,
}

impl<S: ApplicationSchema> FeatureImages<'_, '_, '_, S> {
    pub(super) fn read<R>(
        &self,
        applied: bool,
        root: &<R::Root as worth_query_declaration::facade::application_schema::fragment::RecordSelection>::Value,
    ) -> Result<Option<Arc<R::Value>>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<S, Parameters = ()>,
        R::Value: Send + Sync + 'static,
        <R::Root as worth_query_declaration::facade::application_schema::fragment::RecordSelection>::Value: Clone,
        <<R::Operation as ApplicationOperationMarkerIdentity<S>>::InputBinding as ApplicationStructuredValueBinding>::Value: 'static,
{
        let answer = if applied {
            self.stage.read_edit_image::<R>(
                self.branch,
                self.principal,
                self.scope,
                root,
                &(),
                self.image,
            )
        } else {
            self.stage.application().read_installed_reading::<R>(
                self.stage.phase(),
                self.branch,
                Some(self.image.reading_basis),
                self.principal,
                self.scope,
                root,
                &(),
                None,
            ).map(worth_query_execution::facade::primary_graph::WorthQueryInstalledReadingAnswer::into_value)
        };
        present(answer.map_err(WorthQueryReadDenial::Reading))
    }

    pub(super) fn links<F: WorthQueryFeatureRefresh<S>>(
        &self,
        applied: bool,
        roots: &BTreeSet<FeatureKeyValue<S, F>>,
    ) -> Result<
        WorthQueryFeatureLinks<FeatureKeyValue<S, F>>,
        WorthQueryReadDenial<WorthQueryFeatureLinksDenial>,
    >
    where
        FeatureKeyValue<S, F>: Ord + Clone + Send + Sync,
    {
        let mut links = WorthQueryFeatureLinks::default();
        for root in roots {
            if let Some(found) = self.read::<WorthQueryFeatureLinksReading<F>>(applied, root)? {
                links.absorb(&found);
            }
        }
        Ok(links)
    }

    fn output<F, I>(
        &self,
        applied: bool,
        feature: &FeatureKeyValue<S, F>,
    ) -> Result<Option<Arc<OutputValue<S, F>>>, Denial<S, F, I>>
    where
        F: WorthQueryFeatureRefresh<S>,
        I: WorthQuerySessionIntent<S>,
        FeatureKeyValue<S, F>: Clone,
        OutputValue<S, F>: PartialEq + Send + Sync + 'static,
    {
        self.read::<F::Output>(applied, feature).map_err(|cause| {
            WorthQueryFeatureRefreshDenial::Output {
                feature: feature.clone(),
                cause,
            }
        })
    }

    pub(super) fn schedule<F, I>(
        &self,
        hints: &BTreeSet<FeatureKeyValue<S, F>>,
    ) -> Result<FeatureSchedule<FeatureKeyValue<S, F>, OutputValue<S, F>>, Denial<S, F, I>>
    where
        F: WorthQueryFeatureRefresh<S>,
        I: WorthQuerySessionIntent<S>,
        FeatureKeyValue<S, F>: Ord + Clone + Send + Sync,
        OutputValue<S, F>: PartialEq + Send + Sync + 'static,
    {
        use WorthQueryFeatureRefreshDenial as Refused;
        let covered = self.cover_edit::<F, I>(hints)?;
        let mut roots = consumers_of(&covered.before, &covered.edited);
        roots.extend(covered.edited.iter().cloned());
        let links = self.links::<F>(true, &roots).map_err(Refused::Links)?;
        let mut changed = covered.lifecycle;
        for feature in &covered.edited {
            if !changed.contains(feature)
                && self.output::<F, I>(false, feature)? != self.output::<F, I>(true, feature)?
            {
                changed.insert(feature.clone());
            }
        }
        let mut dirty = relinked(&covered.before, &links, &covered.edited);
        dirty.retain(|feature| links.contains(feature));
        let order = WorthQueryFeatureRefreshSchedule::new(&links, changed, dirty);
        Ok(FeatureSchedule {
            order,
            links,
            roots,
            refreshed: Vec::new(),
            pending: None,
        })
    }

    pub(super) fn next_refresh<F, I>(
        &self,
        schedule: &mut FeatureSchedule<FeatureKeyValue<S, F>, OutputValue<S, F>>,
    ) -> Result<Option<FeatureKeyValue<S, F>>, Denial<S, F, I>>
    where
        F: WorthQueryFeatureRefresh<S>,
        I: WorthQuerySessionIntent<S>,
        FeatureKeyValue<S, F>: Ord + Clone + Send + Sync,
        OutputValue<S, F>: PartialEq + Send + Sync + 'static,
    {
        use WorthQueryFeatureRefreshDenial as Refused;
        if let Some((feature, prior)) = schedule.pending.take() {
            let current = self.output::<F, I>(true, &feature)?;
            let change = if current.is_some() && current == prior {
                WorthQueryFeatureOutputChange::Unchanged
            } else {
                WorthQueryFeatureOutputChange::Changed
            };
            schedule.order.settle(&feature, change);
            schedule.refreshed.push(feature);
        }
        if let Some(feature) = schedule.order.next_refresh() {
            let prior = self.output::<F, I>(false, &feature)?;
            schedule.pending = Some((feature.clone(), prior));
            return Ok(Some(feature));
        }
        if !schedule.order.is_settled()
            || self
                .links::<F>(true, &schedule.roots)
                .map_err(Refused::Links)?
                != schedule.links
        {
            return Err(Refused::LinksMoved);
        }
        Ok(None)
    }
}
