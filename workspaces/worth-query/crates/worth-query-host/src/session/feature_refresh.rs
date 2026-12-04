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
use std::collections::BTreeSet;
use worth_query_declaration::facade::{
    application_operation::{ApplicationMutationBinding, ApplicationMutationIntent},
    application_program::{ApplicationProgramDefinition, FeatureDependsOn, FeatureKeyValue},
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryFeatureLinksDenial, WorthQueryFeatureRefresh, WorthQueryReading,
    WorthQueryReadingMeta,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome,
};

use super::workspace::PersonalWorkspacePermit;
use super::{WorthQueryReadDenial, WorthQuerySessionCommit, WorthQuerySessionRunDenial};
use crate::application_home::WorthQueryPreviewDiscardFailure;

mod links;
mod schedule;
mod settlement;
mod touch_coverage;
pub use settlement::WorthQuerySessionIntent;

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
    /// The candidate could not be assembled or published.
    Envelope(WorthQueryEditEnvelopeExecutionDenial),
    Settlement(WorthQueryEditEnvelopeOutcome),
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
    /// The single commit containing the edit and all selected refreshes.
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
        FeatureKeyValue<S, F>: Ord + Clone + Send + Sync + 'static,
        Denial<S, F, Intent>: Send + 'static,
        OutputValue<S, F>: PartialEq + Send + Sync + 'static,
    {
        let hints = hints.iter().cloned().collect::<BTreeSet<_>>();
        let fork = self.select_workspace_target();
        match settlement::run::<S, P, F, Intent>(&fork, hints, edit) {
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
