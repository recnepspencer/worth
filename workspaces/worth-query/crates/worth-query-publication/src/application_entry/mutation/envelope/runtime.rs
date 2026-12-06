//! Runtime-length authoring uses the same nominal entries and execution spine.
use super::*;
use entry::{CaptureEditStages, EditEntry};
mod discovery;
pub use discovery::WorthQueryDiscoveredEditStage;

type DiscoveryFactory<S, K> =
    dyn Fn(&Arc<ApplicationEditEnvelopeKey<K>>) -> Arc<AuthoredStageDiscovery<S>>;

#[doc(hidden)]
pub struct RuntimeEditStages<S: ApplicationSchema, P: ApplicationProgramDefinition<S>, K> {
    entries: Vec<Box<dyn EditEntry<S, P, K>>>,
    discovery: Option<Box<DiscoveryFactory<S, K>>>,
}

pub struct WorthQueryRuntimeEditEnvelope<'a, 'program, S, P, K>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    envelope: WorthQueryKeyedEditEnvelope<'a, S, RuntimeEditStages<S, P, K>, K>,
    program: &'program WorthQueryProgramApplicationRuntime<S, P>,
}

impl<'a, S: ApplicationSchema, K, Order>
    WorthQueryKeyedEditEnvelope<'a, S, NoEditStages<Order>, K>
{
    pub fn runtime_stages<P: ApplicationProgramDefinition<S>>(
        self,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
    ) -> WorthQueryRuntimeEditEnvelope<'a, '_, S, P, K> {
        WorthQueryRuntimeEditEnvelope {
            program,
            envelope: WorthQueryKeyedEditEnvelope {
                key: self.key,
                expected_head: self.expected_head,
                envelope: WorthQueryEditEnvelope {
                    context: self.envelope.context,
                    brand: self.envelope.brand,
                    stages: RuntimeEditStages {
                        entries: Vec::new(),
                        discovery: None,
                    },
                },
            },
        }
    }
}

impl<S, P, K> WorthQueryRuntimeEditEnvelope<'_, '_, S, P, K>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    /// Requires an exact head when executing a fresh keyed envelope.
    pub fn at_expected_head(mut self, expected: Option<WorthQueryExpectedHead>) -> Self {
        self.envelope.expected_head = expected;
        self
    }

    pub fn push_stage<R, I>(
        &mut self,
        intent: I,
    ) -> WorthQueryEditStageToken<
        <I::Binding as ApplicationMutationBinding<S>>::Result,
        <I::Binding as ApplicationMutationBinding<S>>::Denial,
    >
    where
        I: ApplicationMutationIntent<S> + 'static,
        R: 'static,
        (): super::source::EditStageSource<S, I>,
        entry::TypedEntry<S, I, R>: EditEntry<S, P, K>,
    {
        self.push_stage_with_controls::<R, I, ()>(
            intent,
            (),
            WorthQueryEditStageControls::default(),
        )
    }

    pub fn execute_performed(
        self,
        execution: worth_query_execution::facade::ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        K: serde::Serialize + Send + Sync + 'static,
    {
        self.envelope.advance(
            self.program,
            execution,
            AuthoredEnvelopeResolutionPurpose::Execute,
        )
    }

    /// Executes inside an existing caller-funded advancement of this application.
    pub fn execute_performed_in_advancement(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        K: serde::Serialize + Send + Sync + 'static,
    {
        self.envelope.advance_in_phase(
            self.program,
            phase,
            AuthoredEnvelopeResolutionPurpose::Execute,
        )
    }

    /// Resolve this complete original intent without planning or executing it.
    /// Unseen is descriptive only; no candidate or stage result is produced.
    /// Pending publication that needs recovery remains unavailable here.
    pub fn resolve_idempotency(
        self,
        execution: worth_query_execution::facade::ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>
    where
        K: serde::Serialize + Send + Sync + 'static,
    {
        self.envelope.advance(
            self.program,
            execution,
            AuthoredEnvelopeResolutionPurpose::ResolveOnly,
        )
    }

    /// Capture this stage with its genuine issued row or result-set expectation.
    pub fn push_stage_with_source<R, I, E>(
        &mut self,
        intent: I,
        source: E,
    ) -> WorthQueryEditStageToken<
        <I::Binding as ApplicationMutationBinding<S>>::Result,
        <I::Binding as ApplicationMutationBinding<S>>::Denial,
    >
    where
        I: ApplicationMutationIntent<S> + 'static,
        R: 'static,
        E: super::source::EditStageSource<S, I>,
        entry::TypedEntry<S, I, R, E>: EditEntry<S, P, K>,
    {
        self.push_stage_with_controls::<R, I, E>(
            intent,
            source,
            WorthQueryEditStageControls::default(),
        )
    }

    /// Appends a stage with its own typed preconditions and producer bounds.
    pub fn push_stage_with_controls<R, I, E>(
        &mut self,
        intent: I,
        source: E,
        controls: WorthQueryEditStageControls<S, I>,
    ) -> WorthQueryEditStageToken<
        <I::Binding as ApplicationMutationBinding<S>>::Result,
        <I::Binding as ApplicationMutationBinding<S>>::Denial,
    >
    where
        I: ApplicationMutationIntent<S> + 'static,
        R: 'static,
        E: super::source::EditStageSource<S, I>,
        entry::TypedEntry<S, I, R, E>: EditEntry<S, P, K>,
    {
        self.push_stage_with_key::<R, I, E, _>(
            intent,
            source,
            controls,
            WorthQuerySharedEditStageKey,
        )
    }

    /// Appends a stage whose typed key can differ from the envelope's root key.
    pub fn push_stage_with_key<R, I, E, KeyMode>(
        &mut self,
        intent: I,
        source: E,
        controls: WorthQueryEditStageControls<S, I>,
        key_mode: KeyMode,
    ) -> WorthQueryEditStageToken<
        <I::Binding as ApplicationMutationBinding<S>>::Result,
        <I::Binding as ApplicationMutationBinding<S>>::Denial,
    >
    where
        I: ApplicationMutationIntent<S> + 'static,
        R: 'static,
        E: super::source::EditStageSource<S, I>,
        KeyMode: 'static,
        entry::TypedEntry<S, I, R, E, KeyMode>: EditEntry<S, P, K>,
    {
        let stages = &mut self.envelope.envelope.stages;
        let ordinal = stages.entries.len();
        let entry =
            entry::TypedEntry::<S, I, R, E, KeyMode>::new(intent, source, controls, key_mode);
        let token = WorthQueryEditStageToken {
            brand: self.envelope.envelope.brand.clone(),
            ordinal,
            values: entry.execution.values.settled.clone(),
        };
        stages.entries.push(Box::new(entry));
        token
    }
}

impl<S, P, K> entry::EditStageList<S> for RuntimeEditStages<S, P, K>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    fn len(&self) -> usize {
        self.entries.len()
    }
}

impl<S, P, K> CaptureEditStages<S, P, K> for RuntimeEditStages<S, P, K>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    fn discovery(
        &self,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
    ) -> Option<Arc<AuthoredStageDiscovery<S>>> {
        self.discovery.as_ref().map(|factory| factory(key))
    }
    fn entries<'list>(&'list self, entries: &mut Vec<&'list dyn EditEntry<S, P, K>>) {
        entries.extend(self.entries.iter().map(Box::as_ref));
    }
}
