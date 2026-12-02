//! A session that names the undo step of the next commit it runs.
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
    NoApplicationMutationSource,
};
use worth_store_application::HomeUndoStepLabel;

use super::UndoDenial;
use crate::application_home::branch_catalog::record_step_label;
use crate::program::InstallableProgram;
use crate::session::{
    WorthQueryAutoIdempotencyKey, WorthQueryHostSession, WorthQueryOwnedSession,
    WorthQueryOwnedSessionDenial, WorthQuerySessionCommit, WorthQuerySessionRunDenial,
};

type Binding<P, Intent> =
    <Intent as ApplicationMutationIntent<<P as InstallableProgram>::Schema>>::Binding;
type Committed<P, Intent> = WorthQuerySessionCommit<
    <Binding<P, Intent> as ApplicationMutationBinding<<P as InstallableProgram>::Schema>>::Result,
>;
type RunDenial<P, Intent> = WorthQuerySessionRunDenial<
    <Binding<P, Intent> as ApplicationMutationBinding<<P as InstallableProgram>::Schema>>::Denial,
>;

/// A session whose next commit is recorded as one labelled undo step, from
/// [`WorthQueryHostSession::with_step_label`].
pub struct LabeledSession<'call, 'home, P: InstallableProgram> {
    session: &'call WorthQueryHostSession<'home, P::Schema, P>,
    label: HomeUndoStepLabel,
}

/// [`LabeledSession`] for an owned session.
pub struct OwnedLabeledSession<'session, P: InstallableProgram> {
    session: &'session WorthQueryOwnedSession<P::Schema, P>,
    label: HomeUndoStepLabel,
}

fn checked(label: String) -> Result<HomeUndoStepLabel, UndoDenial> {
    HomeUndoStepLabel::new(label).map_err(|_| UndoDenial::InvalidLabel)
}

impl<'call, 'home, P: InstallableProgram> LabeledSession<'call, 'home, P> {
    pub(super) fn new(
        session: &'call WorthQueryHostSession<'home, P::Schema, P>,
        label: String,
    ) -> Result<Self, UndoDenial> {
        Ok(Self {
            session,
            label: checked(label)?,
        })
    }

    /// [`WorthQueryHostSession::run`], recording the label as the commit's
    /// undo step. The commit stands if the label cannot be recorded; its step
    /// then undoes unlabelled.
    pub fn run<Intent>(&self, intent: Intent) -> Result<Committed<P, Intent>, RunDenial<P, Intent>>
    where
        Intent: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Intent::Binding as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
    {
        let committed = self.session.run(intent)?;
        let commit = committed
            .receipt()
            .committed_product_publication()
            .composite_commit();
        record_step_label(self.session, commit, self.label.clone());
        Ok(committed)
    }
}

impl<'session, P: InstallableProgram> OwnedLabeledSession<'session, P> {
    pub(super) fn new(
        session: &'session WorthQueryOwnedSession<P::Schema, P>,
        label: String,
    ) -> Result<Self, UndoDenial> {
        Ok(Self {
            session,
            label: checked(label)?,
        })
    }

    /// [`LabeledSession::run`] on the owned session's Home.
    pub fn run<Intent>(
        &self,
        intent: Intent,
    ) -> Result<Committed<P, Intent>, WorthQueryOwnedSessionDenial<RunDenial<P, Intent>>>
    where
        Intent: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Intent::Binding as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
    {
        let label = &self.label;
        self.session
            .with_session(|session| {
                LabeledSession {
                    session,
                    label: label.clone(),
                }
                .run(intent)
            })
            .map_err(|_| WorthQueryOwnedSessionDenial::HomeClosed)?
            .map_err(WorthQueryOwnedSessionDenial::Denied)
    }
}
