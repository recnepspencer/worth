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
use std::{collections::BTreeSet, marker::PhantomData};

use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        NoApplicationMutationSource,
    },
    application_program::{ApplicationProgramDefinition, FeatureDependsOn, FeatureKeyValue},
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryFeatureLinks, WorthQueryFeatureLinksDenial, WorthQueryFeatureLinksReading,
    WorthQueryFeatureOutputChange, WorthQueryFeatureRefresh, WorthQueryFeatureRefreshSchedule,
    WorthQueryReading, WorthQueryReadingMeta,
};

use super::workspace::PersonalWorkspacePermit;
use super::{
    WorthQueryAutoIdempotencyKey, WorthQueryHostSession, WorthQueryReadDenial,
    WorthQuerySessionCommit, WorthQuerySessionRunDenial, WorthQuerySessionSnapshot,
    WorthQuerySessionSnapshotDenial,
};
use crate::application_home::WorthQueryPreviewDiscardFailure;

mod links;
use links::{consumers_of, present, relinked};
mod touch_coverage;
use touch_coverage::CoveredEdit;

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
    /// The fork's exact pre-edit or post-edit read basis could not be pinned.
    Snapshot(WorthQuerySessionSnapshotDenial),
    /// The edit's touches could not be covered by the supplied feature cone.
    IncompleteTouchCoverage,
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
    /// `hints` locates the feature cone. Refuses if exact commit touches
    /// identify a feature outside that cone.
    ///
    /// Output reads are limited to touched features and the consumers
    /// actually selected for refresh.
    #[expect(
        clippy::type_complexity,
        reason = "both outcomes name the caller's own types"
    )]
    pub fn run_refreshing<F, Intent>(
        self,
        hints: &[FeatureKeyValue<S, F>],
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
        let hints = hints.iter().cloned().collect();
        match refresh.run(&hints, edit) {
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
        hints: &BTreeSet<FeatureKeyValue<S, F>>,
        edit: Intent,
    ) -> Result<(Committed<S, Intent>, Vec<FeatureKeyValue<S, F>>), Denial<S, F, Intent>> {
        use WorthQueryFeatureRefreshDenial as Refused;
        let before = self.fork.pin_snapshot().map_err(Refused::Snapshot)?;
        // A retired root can no longer authorize a read at the head.
        let hinted_before = Self::links(&before, hints).map_err(Refused::Links)?;
        let commit = edit.run_in(self.fork).map_err(Refused::Edit)?;
        let after = self.fork.pin_snapshot().map_err(Refused::Snapshot)?;
        let CoveredEdit {
            edited,
            births,
            retired,
            links_before,
        } = self.cover_edit::<Intent>(&after, &before, hints, hinted_before, &commit)?;
        let mut roots = consumers_of(&links_before, &edited);
        roots.extend(edited.iter().cloned());
        let links = Self::links(&after, &roots).map_err(Refused::Links)?;
        let output = |snapshot: &WorthQuerySessionSnapshot<'_, '_, S, P>,
                      feature: &FeatureKeyValue<S, F>| {
            present(snapshot.read::<F::Output>(feature, &())).map_err(|cause| Refused::Output {
                feature: feature.clone(),
                cause,
            })
        };
        let mut changed = BTreeSet::new();
        for feature in &edited {
            if births.contains(feature)
                || retired.contains(feature)
                || output(&before, feature)? != output(&after, feature)?
            {
                changed.insert(feature.clone());
            }
        }
        let mut dirty = relinked(&links_before, &links, &edited);
        dirty.retain(|feature| links.contains(feature));
        let mut schedule = WorthQueryFeatureRefreshSchedule::new(&links, changed, dirty);
        let mut refreshed = Vec::new();
        while let Some(feature) = schedule.next_refresh() {
            let prior = output(&before, &feature)?;
            let run = F::refresh(feature.clone()).run_in(self.fork);
            run.map_err(|cause| Refused::Refresh {
                feature: feature.clone(),
                cause,
            })?;
            let current = self.fork.pin_snapshot().map_err(Refused::Snapshot)?;
            let now = output(&current, &feature)?;
            let change = match now.is_some() && now == prior {
                true => WorthQueryFeatureOutputChange::Unchanged,
                false => WorthQueryFeatureOutputChange::Changed,
            };
            schedule.settle(&feature, change);
            refreshed.push(feature);
        }
        let settled = self.fork.pin_snapshot().map_err(Refused::Snapshot)?;
        if !schedule.is_settled() || Self::links(&settled, &roots).map_err(Refused::Links)? != links
        {
            return Err(Refused::LinksMoved);
        }
        Ok((commit, refreshed))
    }

    /// The links downstream of `roots`, skipping roots that do not exist.
    fn links(
        snapshot: &WorthQuerySessionSnapshot<'_, '_, S, P>,
        roots: &BTreeSet<FeatureKeyValue<S, F>>,
    ) -> Result<
        WorthQueryFeatureLinks<FeatureKeyValue<S, F>>,
        WorthQueryReadDenial<WorthQueryFeatureLinksDenial>,
    > {
        let mut links = WorthQueryFeatureLinks::default();
        for root in roots {
            let read = snapshot.read::<WorthQueryFeatureLinksReading<F>>(root, &());
            if let Some(found) = present(read)? {
                links.absorb(&found);
            }
        }
        Ok(links)
    }
}
