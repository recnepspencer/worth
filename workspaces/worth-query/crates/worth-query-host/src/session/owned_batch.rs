//! Lend an owned session's borrowed batch API for each envelope.
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};
use worth_query_publication::facade::application_entry::{
    CaptureEditStages, NoEditStages, WorthQueryEditEnvelope, WorthQueryEditEnvelopeExecutionDenial,
    WorthQueryEditEnvelopeOutcome, WorthQueryKeyedEditEnvelope, WorthQueryRuntimeEditEnvelope,
};

use super::{SessionBatch, WorthQueryOwnedSession, WorthQueryOwnedSessionDenial};
use crate::application_home::branch_catalog::HomeUndoStepLabel;

type Outcome = Result<
    WorthQueryEditEnvelopeOutcome,
    WorthQueryOwnedSessionDenial<WorthQueryEditEnvelopeExecutionDenial>,
>;

/// Author edit envelopes through an owned session.
pub struct OwnedSessionBatch<'session, S: ApplicationSchema, P> {
    session: &'session WorthQueryOwnedSession<S, P>,
    label: Option<HomeUndoStepLabel>,
}

impl<S: ApplicationSchema, P> WorthQueryOwnedSession<S, P> {
    pub fn batch(&self) -> OwnedSessionBatch<'_, S, P> {
        OwnedSessionBatch::new(self, None)
    }
}

impl<'session, S: ApplicationSchema, P> OwnedSessionBatch<'session, S, P> {
    pub(super) fn new(
        session: &'session WorthQueryOwnedSession<S, P>,
        label: Option<HomeUndoStepLabel>,
    ) -> Self {
        Self { session, label }
    }
}

impl<S: ApplicationSchema + 'static, P: ApplicationProgramDefinition<S> + 'static>
    OwnedSessionBatch<'_, S, P>
{
    /// [`SessionBatch::edit_envelope`] on the owned session.
    pub fn edit_envelope<Stages, Key>(
        &self,
        author: impl for<'request> FnOnce(
            WorthQueryEditEnvelope<'request, S, NoEditStages>,
        )
            -> WorthQueryKeyedEditEnvelope<'request, S, Stages, Key>,
    ) -> Outcome
    where
        Stages: CaptureEditStages<S, P, Key>,
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.execute(|batch| batch.edit_envelope(author))
    }

    /// [`SessionBatch::runtime_stages`] on the owned session.
    pub fn runtime_stages<Key>(
        &self,
        key: Key,
        author: impl FnOnce(&mut WorthQueryRuntimeEditEnvelope<'_, '_, S, P, Key>),
    ) -> Outcome
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.execute(|batch| batch.runtime_stages(key, author))
    }

    /// [`SessionBatch::ordered_runtime_stages`] on the owned session.
    pub fn ordered_runtime_stages<Key>(
        &self,
        key: Key,
        author: impl FnOnce(&mut WorthQueryRuntimeEditEnvelope<'_, '_, S, P, Key>),
    ) -> Outcome
    where
        Key: serde::Serialize + Send + Sync + 'static,
    {
        self.execute(|batch| batch.ordered_runtime_stages(key, author))
    }

    fn execute(
        &self,
        call: impl FnOnce(
            SessionBatch<'_, '_, S, P>,
        ) -> Result<
            WorthQueryEditEnvelopeOutcome,
            WorthQueryEditEnvelopeExecutionDenial,
        >,
    ) -> Outcome {
        self.session
            .try_with_session(|session| call(SessionBatch::new(session, self.label.clone())))
    }
}
