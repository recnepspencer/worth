//! `gesture.run_refreshing::<F, _>(edited, edit)`: an edit, then a refresh of
//! every downstream feature it reached, on the gesture's own branch.
//!
//! Sources are refreshed before the features depending on them, each feature
//! at most once, and a feature whose sources all produce what they did before
//! is left alone. Nothing is visible outside the gesture until its adoption,
//! and a refusal discards the gesture, so no partial refresh can be adopted.
//!
//! ```text
//! let gesture = session.workspace().begin_gesture("resize")?;
//! let refreshed = gesture.run_refreshing::<PartFeatures, _>(&[sketch], Resize { .. })?;
//! home.branches().adopt_preview(refreshed.into_permit().complete())?;
//! ```
use std::{
    collections::{BTreeMap, BTreeSet},
    marker::PhantomData,
    sync::Arc,
};

use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        NoApplicationMutationSource,
    },
    application_program::{ApplicationProgramDefinition, FeatureDependsOn, FeatureKeyValue},
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryEntityResolutionDenialKind, WorthQueryEntityResolutionRefusalKind,
    WorthQueryFeatureLinks, WorthQueryFeatureLinksDenial, WorthQueryFeatureLinksReading,
    WorthQueryFeatureOutputChange, WorthQueryFeatureRefresh, WorthQueryFeatureRefreshSchedule,
    WorthQueryReading, WorthQueryReadingMeta, WorthQuerySessionReadingDenial,
};

use super::workspace::PersonalWorkspacePermit;
use super::{
    WorthQueryAutoIdempotencyKey, WorthQueryHostSession, WorthQueryReadDenial,
    WorthQuerySessionCommit, WorthQuerySessionRunDenial,
};
use crate::application_home::WorthQueryPreviewDiscardFailure;

type Binding<S, I> = <I as ApplicationMutationIntent<S>>::Binding;
type Committed<S, I> =
    WorthQuerySessionCommit<<Binding<S, I> as ApplicationMutationBinding<S>>::Result>;
type Denied<S, I> = <Binding<S, I> as ApplicationMutationBinding<S>>::Denial;
type Output<S, F> = <F as WorthQueryFeatureRefresh<S>>::Output;
type OutputValue<S, F> = <Output<S, F> as WorthQueryReading<S>>::Value;
type OutputStopped<S, F> = <Output<S, F> as WorthQueryReadingMeta<S>>::Stopped;
type Denial<S, F, I> = WorthQueryFeatureRefreshDenial<
    FeatureKeyValue<S, F>,
    Denied<S, I>,
    Denied<S, <F as FeatureDependsOn<S>>::Refresh>,
    OutputStopped<S, F>,
>;

/// An intent [`WorthQueryHostSession::run`] accepts.
pub trait WorthQuerySessionIntent<S: ApplicationSchema>: ApplicationMutationIntent<S> {
    fn run_in<P: ApplicationProgramDefinition<S>>(
        self,
        session: &WorthQueryHostSession<'_, S, P>,
    ) -> Result<Committed<S, Self>, WorthQuerySessionRunDenial<Denied<S, Self>>>;
}

impl<S, Intent> WorthQuerySessionIntent<S> for Intent
where
    S: ApplicationSchema,
    Intent: ApplicationMutationIntent<S> + Clone + Send + Sync,
    Intent::Binding: ApplicationMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
    <Intent::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    <Intent::Binding as ApplicationMutationBinding<S>>::IdempotencyKey:
        WorthQueryAutoIdempotencyKey,
    <Intent::Binding as ApplicationMutationBinding<S>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            S,
            <Intent::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
        >,
{
    fn run_in<P: ApplicationProgramDefinition<S>>(
        self,
        session: &WorthQueryHostSession<'_, S, P>,
    ) -> Result<Committed<S, Self>, WorthQuerySessionRunDenial<Denied<S, Self>>> {
        session.run(self)
    }
}

/// Why an edit and its refresh were not completed.
#[derive(Debug)]
pub enum WorthQueryFeatureRefreshDenial<Key, Edit, Refresh, Stopped> {
    /// The edit itself was refused.
    Edit(WorthQuerySessionRunDenial<Edit>),
    /// The links between features could not be observed.
    Links(WorthQueryReadDenial<WorthQueryFeatureLinksDenial>),
    /// A feature's output could not be read.
    Output {
        feature: Key,
        cause: WorthQueryReadDenial<Stopped>,
    },
    /// A feature's refresh was refused.
    Refresh {
        feature: Key,
        cause: WorthQuerySessionRunDenial<Refresh>,
    },
    /// An edited feature exists neither before nor after the edit.
    UnknownFeature(Key),
    /// A refresh changed links, so the order it ran in was not theirs.
    LinksMoved,
}

/// A refused edit and refresh. The gesture's branch was discarded.
pub struct WorthQueryFeatureRefreshFailure<'home, S: ApplicationSchema, Denial> {
    denial: Denial,
    retained: Option<WorthQueryPreviewDiscardFailure<'home, S>>,
}

impl<'home, S: ApplicationSchema, Denial> WorthQueryFeatureRefreshFailure<'home, S, Denial> {
    pub const fn denial(&self) -> &Denial {
        &self.denial
    }

    /// The denial, and the branch when even discarding it was refused.
    pub fn into_parts(self) -> (Denial, Option<WorthQueryPreviewDiscardFailure<'home, S>>) {
        (self.denial, self.retained)
    }
}

impl<S: ApplicationSchema, Denial: std::fmt::Debug> std::fmt::Debug
    for WorthQueryFeatureRefreshFailure<'_, S, Denial>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryFeatureRefreshFailure")
            .field("denial", &self.denial)
            .field("retained", &self.retained)
            .finish()
    }
}

/// A committed edit and the features refreshed after it.
#[must_use = "adopt or cancel the gesture"]
pub struct WorthQueryFeaturesRefreshed<'call, 'home, S: ApplicationSchema, P, Key, Edited> {
    permit: PersonalWorkspacePermit<'call, 'home, S, P>,
    commit: WorthQuerySessionCommit<Edited>,
    refreshed: Vec<Key>,
}

impl<'call, 'home, S: ApplicationSchema, P, Key, Edited>
    WorthQueryFeaturesRefreshed<'call, 'home, S, P, Key, Edited>
{
    /// The edit's own commit.
    pub const fn commit(&self) -> &WorthQuerySessionCommit<Edited> {
        &self.commit
    }

    /// Every refreshed feature, in the order they were refreshed.
    pub fn refreshed(&self) -> &[Key] {
        &self.refreshed
    }

    /// The gesture, to continue, adopt or cancel.
    pub fn into_permit(self) -> PersonalWorkspacePermit<'call, 'home, S, P> {
        self.permit
    }
}

impl<'call, 'home, S, P> PersonalWorkspacePermit<'call, 'home, S, P>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    /// Runs `edit`, then refreshes every feature of `F` it reached.
    ///
    /// `edited` names every feature the edit creates, removes or changes,
    /// including a consumer whose links it changes.
    ///
    /// Complexity: one output reading per feature downstream of `edited`, and
    /// for each refreshed feature one commit and one further reading.
    #[expect(
        clippy::type_complexity,
        reason = "both outcomes name the caller's own types"
    )]
    pub fn run_refreshing<F, Intent>(
        self,
        edited: &[FeatureKeyValue<S, F>],
        edit: Intent,
    ) -> Result<
        WorthQueryFeaturesRefreshed<
            'call,
            'home,
            S,
            P,
            FeatureKeyValue<S, F>,
            <Intent::Binding as ApplicationMutationBinding<S>>::Result,
        >,
        WorthQueryFeatureRefreshFailure<'home, S, Denial<S, F, Intent>>,
    >
    where
        F: WorthQueryFeatureRefresh<S, Refresh: WorthQuerySessionIntent<S>>,
        Intent: WorthQuerySessionIntent<S>,
        FeatureKeyValue<S, F>: Ord + Clone + Send + Sync,
        OutputValue<S, F>: PartialEq + Send + Sync + 'static,
    {
        let refresh = FeatureRefresh::<S, P, F> {
            fork: &self.select_workspace_target(),
            family: PhantomData,
        };
        let edited = edited.iter().cloned().collect();
        match refresh.run(&edited, edit) {
            Ok((commit, refreshed)) => Ok(WorthQueryFeaturesRefreshed {
                permit: self,
                commit,
                refreshed,
            }),
            Err(denial) => Err(WorthQueryFeatureRefreshFailure {
                denial,
                retained: self.cancel().err(),
            }),
        }
    }
}

/// One family's refresh on one branch.
struct FeatureRefresh<'fork, 'session, S: ApplicationSchema, P, F> {
    fork: &'fork WorthQueryHostSession<'session, S, P>,
    family: PhantomData<fn() -> F>,
}

impl<S, P, F> FeatureRefresh<'_, '_, S, P, F>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
    F: WorthQueryFeatureRefresh<S, Refresh: WorthQuerySessionIntent<S>>,
    FeatureKeyValue<S, F>: Ord + Clone + Send + Sync,
    OutputValue<S, F>: PartialEq + Send + Sync + 'static,
{
    fn run<Intent: WorthQuerySessionIntent<S>>(
        &self,
        edited: &BTreeSet<FeatureKeyValue<S, F>>,
        edit: Intent,
    ) -> Result<(Committed<S, Intent>, Vec<FeatureKeyValue<S, F>>), Denial<S, F, Intent>> {
        use WorthQueryFeatureRefreshDenial as Refused;
        let output = |feature: &FeatureKeyValue<S, F>| {
            self.output(feature).map_err(|cause| Refused::Output {
                feature: feature.clone(),
                cause,
            })
        };
        // Every output is taken before the edit: an output reading may observe
        // its sources, so a later one could already show the edit.
        let links_before = self.links(edited).map_err(Refused::Links)?;
        let mut before = BTreeMap::new();
        for feature in links_before.features() {
            if let Some(value) = output(feature)? {
                before.insert(feature.clone(), value);
            }
        }
        let commit = edit.run_in(self.fork).map_err(Refused::Edit)?;
        let mut changed = BTreeSet::new();
        for feature in edited {
            match (before.get(feature), output(feature)?) {
                (None, None) => return Err(Refused::UnknownFeature(feature.clone())),
                (was, now) if was != now.as_ref() => changed.insert(feature.clone()),
                _ => false,
            };
        }
        // A consumer the edit unlinked is reached only as a root of its own.
        let mut roots = consumers_of(&links_before, edited);
        roots.extend(edited.iter().cloned());
        let links = self.links(&roots).map_err(Refused::Links)?;
        let mut dirty = relinked(&links_before, &links, edited);
        dirty.retain(|feature| links.contains(feature));
        let mut schedule = WorthQueryFeatureRefreshSchedule::new(&links, changed, dirty);
        let mut refreshed = Vec::new();
        while let Some(feature) = schedule.next_refresh() {
            let run = F::refresh(feature.clone()).run_in(self.fork);
            run.map_err(|cause| Refused::Refresh {
                feature: feature.clone(),
                cause,
            })?;
            let now = output(&feature)?;
            let change = match now.is_some() && now.as_ref() == before.get(&feature) {
                true => WorthQueryFeatureOutputChange::Unchanged,
                false => WorthQueryFeatureOutputChange::Changed,
            };
            schedule.settle(&feature, change);
            refreshed.push(feature);
        }
        if !schedule.is_settled() || self.links(&roots).map_err(Refused::Links)? != links {
            return Err(Refused::LinksMoved);
        }
        Ok((commit, refreshed))
    }

    /// The links downstream of `roots`, skipping roots that do not exist.
    fn links(
        &self,
        roots: &BTreeSet<FeatureKeyValue<S, F>>,
    ) -> Result<
        WorthQueryFeatureLinks<FeatureKeyValue<S, F>>,
        WorthQueryReadDenial<WorthQueryFeatureLinksDenial>,
    > {
        let mut links = WorthQueryFeatureLinks::default();
        for root in roots {
            let read = self
                .fork
                .read::<WorthQueryFeatureLinksReading<F>>(root, &());
            if let Some(found) = present(read)? {
                links.absorb(&found);
            }
        }
        Ok(links)
    }

    /// What `feature` produces, if it exists.
    fn output(
        &self,
        feature: &FeatureKeyValue<S, F>,
    ) -> Result<Option<Arc<OutputValue<S, F>>>, WorthQueryReadDenial<OutputStopped<S, F>>> {
        present(self.fork.read::<F::Output>(feature, &()))
    }
}

/// An answer, or `None` where its root does not exist.
fn present<V, Stopped>(
    read: Result<V, WorthQueryReadDenial<Stopped>>,
) -> Result<Option<V>, WorthQueryReadDenial<Stopped>> {
    use WorthQueryEntityResolutionDenialKind::Refused;
    use WorthQueryEntityResolutionRefusalKind::UnknownEntity;
    match read {
        Err(WorthQueryReadDenial::Reading(WorthQuerySessionReadingDenial::Root(denial)))
            if matches!(denial.kind(), Refused(UnknownEntity)) =>
        {
            Ok(None)
        }
        read => read.map(Some),
    }
}

/// The features depending directly on one of `sources`.
fn consumers_of<Key: Ord + Clone>(
    links: &WorthQueryFeatureLinks<Key>,
    sources: &BTreeSet<Key>,
) -> BTreeSet<Key> {
    links
        .links()
        .filter(|(_, source)| sources.contains(source))
        .map(|(consumer, _)| consumer.clone())
        .collect()
}

/// The consumers that gained or lost a link at one of `edited`, the only
/// features whose links were observed completely both times.
fn relinked<Key: Ord + Clone>(
    before: &WorthQueryFeatureLinks<Key>,
    after: &WorthQueryFeatureLinks<Key>,
    edited: &BTreeSet<Key>,
) -> BTreeSet<Key> {
    let at_edited = |links: &WorthQueryFeatureLinks<Key>| -> BTreeSet<(Key, Key)> {
        links
            .links()
            .filter(|(consumer, source)| edited.contains(consumer) || edited.contains(source))
            .map(|(consumer, source)| (consumer.clone(), source.clone()))
            .collect()
    };
    let (before, after) = (at_edited(before), at_edited(after));
    before
        .symmetric_difference(&after)
        .map(|(consumer, _)| consumer.clone())
        .collect()
}
