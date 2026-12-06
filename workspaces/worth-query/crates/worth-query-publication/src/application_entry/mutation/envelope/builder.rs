//! Stage order and tokens are request-owned; only execute performs work.
use super::*;
pub struct DeclaredEditOrder;
pub struct OrderedEditOrder;
pub struct NoEditStages<Order = DeclaredEditOrder>(pub(super) PhantomData<fn() -> Order>);
pub struct WithEditStage<Previous, Stage> {
    pub(super) previous: Previous,
    pub(super) stage: Stage,
}
pub struct WorthQueryEditEnvelope<'a, S, Stages> {
    pub(super) context: EnvelopeContext<'a, S>,
    pub(super) stages: Stages,
    pub(super) brand: Arc<()>,
}
pub struct WorthQueryKeyedEditEnvelope<'a, S, Stages, Key> {
    pub(super) envelope: WorthQueryEditEnvelope<'a, S, Stages>,
    pub(super) key: Key,
    pub(super) expected_head: Option<WorthQueryExpectedHead>,
}
impl<'a, S: ApplicationSchema> WorthQueryApplicationRequest<'a, 'a, 'a, S> {
    pub fn edit_envelope(&self) -> WorthQueryEditEnvelope<'a, S, NoEditStages> {
        WorthQueryEditEnvelope {
            context: EnvelopeContext {
                application: self.application,
                principal: self.principal,
                scope: self.scope,
                branch: self.branch,
                order: ApplicationEditEnvelopeOrder::DeclaredDependencies,
            },
            stages: NoEditStages(PhantomData),
            brand: Arc::new(()),
        }
    }
}
impl<'a, S: ApplicationSchema> WorthQueryEditEnvelope<'a, S, NoEditStages> {
    /// Chooses positioned execution before the first stage is authored.
    pub fn ordered(self) -> WorthQueryEditEnvelope<'a, S, NoEditStages<OrderedEditOrder>> {
        WorthQueryEditEnvelope {
            context: EnvelopeContext {
                order: ApplicationEditEnvelopeOrder::OrderedAuthored,
                ..self.context
            },
            stages: NoEditStages(PhantomData),
            brand: self.brand,
        }
    }
}
impl<'a, S: ApplicationSchema, Stages> WorthQueryEditEnvelope<'a, S, Stages> {
    pub fn stage<Root, Intent>(
        self,
        intent: Intent,
    ) -> WorthQueryEditEnvelope<'a, S, WithEditStage<Stages, entry::TypedEntry<S, Intent, Root>>>
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    {
        self.stage_with_controls(intent, (), WorthQueryEditStageControls::default())
    }

    /// Appends a stage with its original typed source expectation.
    pub fn stage_with_source<Root, Intent, Source>(
        self,
        intent: Intent,
        source: Source,
    ) -> WorthQueryEditEnvelope<
        'a,
        S,
        WithEditStage<Stages, entry::TypedEntry<S, Intent, Root, Source>>,
    >
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
        Source: super::source::EditStageSource<S, Intent>,
    {
        self.stage_with_controls(intent, source, WorthQueryEditStageControls::default())
    }

    pub fn stage_with_controls<Root, Intent, Source>(
        self,
        intent: Intent,
        source: Source,
        controls: WorthQueryEditStageControls<S, Intent>,
    ) -> WorthQueryEditEnvelope<
        'a,
        S,
        WithEditStage<Stages, entry::TypedEntry<S, Intent, Root, Source>>,
    >
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    {
        self.stage_with_key(intent, source, controls, WorthQuerySharedEditStageKey)
    }

    /// Adds an authored stage with an explicit or derived typed key.
    pub fn stage_with_key<Root, Intent, Source, KeyMode>(
        self,
        intent: Intent,
        source: Source,
        controls: WorthQueryEditStageControls<S, Intent>,
        key_mode: KeyMode,
    ) -> WorthQueryEditEnvelope<
        'a,
        S,
        WithEditStage<Stages, entry::TypedEntry<S, Intent, Root, Source, KeyMode>>,
    >
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    {
        WorthQueryEditEnvelope {
            context: self.context,
            brand: self.brand,
            stages: WithEditStage {
                previous: self.stages,
                stage: entry::TypedEntry::new(intent, source, controls, key_mode),
            },
        }
    }
    pub fn idempotency<Key>(self, key: Key) -> WorthQueryKeyedEditEnvelope<'a, S, Stages, Key> {
        WorthQueryKeyedEditEnvelope {
            envelope: self,
            key,
            expected_head: None,
        }
    }
}
impl<S, Previous, Root, Intent, Source, KeyMode>
    WorthQueryEditEnvelope<
        '_,
        S,
        WithEditStage<Previous, entry::TypedEntry<S, Intent, Root, Source, KeyMode>>,
    >
where
    S: ApplicationSchema,
    Previous: EditStageList<S>,
    Intent: ApplicationMutationIntent<S>,
{
    /// Retains typed access to the last stage's live result or domain refusal.
    pub fn last_stage_token(
        &self,
    ) -> WorthQueryEditStageToken<
        <Intent::Binding as ApplicationMutationBinding<S>>::Result,
        <Intent::Binding as ApplicationMutationBinding<S>>::Denial,
    > {
        WorthQueryEditStageToken {
            brand: self.brand.clone(),
            ordinal: self.stages.previous.len(),
            values: self.stages.stage.execution.values.settled.clone(),
        }
    }
}
