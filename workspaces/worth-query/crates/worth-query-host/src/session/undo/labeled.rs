//! A session that names the undo step of the next commit it runs.
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
    NoApplicationMutationSource,
};

use super::{LabeledSessionWorkflows, OwnedLabeledSessionWorkflows, UndoDenial};
use crate::application_home::branch_catalog::{record_step_label, HomeUndoStepLabel};
use crate::program::InstallableProgram;
use crate::session::{
    OwnedSessionBatch, SessionBatch, WorthQueryAutoIdempotencyKey, WorthQueryHostSession,
    WorthQueryOwnedSession, WorthQueryOwnedSessionDenial, WorthQuerySessionCommit,
    WorthQuerySessionRunDenial,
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
    pub(super) session: &'call WorthQueryHostSession<'home, P::Schema, P>,
    pub(super) label: HomeUndoStepLabel,
}

/// [`LabeledSession`] for an owned session.
pub struct OwnedLabeledSession<'session, P: InstallableProgram> {
    pub(super) session: &'session WorthQueryOwnedSession<P::Schema, P>,
    pub(super) label: HomeUndoStepLabel,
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

    /// Label each newly committed envelope authored through this batch handle.
    /// As with [`LabeledSession::run`], the commit stands if recording the label fails.
    pub fn batch(self) -> SessionBatch<'call, 'home, P::Schema, P> {
        SessionBatch::new(self.session, Some(self.label))
    }

    /// Label the commit of the next workflow birth or operation.
    pub fn workflows(self) -> LabeledSessionWorkflows<'call, 'home, P> {
        LabeledSessionWorkflows(self)
    }

    /// [`WorthQueryHostSession::run`], recording the label as the commit's
    /// undo step. The commit stands if the label cannot be recorded; its step
    /// then undoes unlabelled.
    pub fn run<Intent>(self, intent: Intent) -> Result<Committed<P, Intent>, RunDenial<P, Intent>>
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
        Ok(self.record_commit(committed))
    }

    /// Run with a caller-supplied idempotency key and label the resulting undo step.
    pub fn run_with_key<Intent>(
        self,
        intent: Intent,
        key: &<Binding<P, Intent> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<Committed<P, Intent>, RunDenial<P, Intent>>
    where
        Intent: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Intent::Binding as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
    {
        let committed = self.session.run_with_key(intent, key)?;
        Ok(self.record_commit(committed))
    }

    pub(super) fn record_commit<R>(
        self,
        committed: WorthQuerySessionCommit<R>,
    ) -> WorthQuerySessionCommit<R> {
        let commit = committed
            .receipt()
            .committed_product_publication()
            .composite_commit();
        record_step_label(self.session, commit, self.label);
        committed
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

    /// Label each newly committed envelope authored through this batch handle.
    /// As with [`LabeledSession::run`], the commit stands if recording the label fails.
    pub fn batch(self) -> OwnedSessionBatch<'session, P::Schema, P> {
        OwnedSessionBatch::new(self.session, Some(self.label))
    }

    /// Label the commit of the next workflow birth or operation on the owned session.
    pub fn workflows(self) -> OwnedLabeledSessionWorkflows<'session, P> {
        OwnedLabeledSessionWorkflows(self)
    }

    /// [`LabeledSession::run`] on the owned session's Home.
    pub fn run<Intent>(
        self,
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
        let label = self.label;
        self.session
            .try_with_session(|session| LabeledSession { session, label }.run(intent))
    }

    /// [`LabeledSession::run_with_key`] on the owned session's Home.
    pub fn run_with_key<Intent>(
        self,
        intent: Intent,
        key: &<Binding<P, Intent> as ApplicationMutationBinding<P::Schema>>::IdempotencyKey,
    ) -> Result<Committed<P, Intent>, WorthQueryOwnedSessionDenial<RunDenial<P, Intent>>>
    where
        Intent: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<P::Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                P::Schema,
                <Intent::Binding as ApplicationMutationBinding<P::Schema>>::PrincipalIdentity,
            >,
    {
        let label = self.label;
        self.session
            .try_with_session(|session| LabeledSession { session, label }.run_with_key(intent, key))
    }
}
