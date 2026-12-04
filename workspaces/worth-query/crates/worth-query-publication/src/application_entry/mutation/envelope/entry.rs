//! The heterogeneous stage list keeps each installed binding and root nominal.
use super::*;
mod admission;
mod erased;
pub mod outputs;
mod stage_capture;
pub(in crate::application_entry) mod typed;
use outputs::EditStageOutputs;
mod sealed {
    pub trait Stages {}
    impl<Order> Stages for super::NoEditStages<Order> {}
    impl<P: Stages, Stage> Stages for super::WithEditStage<P, Stage> {}
    impl<S, P, K> Stages for super::super::runtime::RuntimeEditStages<S, P, K>
    where
        S: super::ApplicationSchema,
        P: super::ApplicationProgramDefinition<S>,
    {
    }
}
pub trait EditStageList<S: ApplicationSchema>: sealed::Stages {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
impl<S: ApplicationSchema, Order> EditStageList<S> for NoEditStages<Order> {
    fn len(&self) -> usize {
        0
    }
}
impl<S, Prev, Stage> EditStageList<S> for WithEditStage<Prev, Stage>
where
    S: ApplicationSchema,
    Prev: EditStageList<S>,
{
    fn len(&self) -> usize {
        self.previous.len() + 1
    }
}
#[doc(hidden)]
pub trait CaptureEditStages<S: ApplicationSchema, P: ApplicationProgramDefinition<S>, K>:
    EditStageList<S>
{
    fn entries<'list>(&'list self, entries: &mut Vec<&'list dyn EditEntry<S, P, K>>);
    fn discovery(
        &self,
        _key: &Arc<ApplicationEditEnvelopeKey<K>>,
    ) -> Option<Arc<AuthoredStageDiscovery<S>>> {
        None
    }
}
impl<S: ApplicationSchema, P: ApplicationProgramDefinition<S>, K, Order> CaptureEditStages<S, P, K>
    for NoEditStages<Order>
{
    fn entries<'list>(&'list self, _: &mut Vec<&'list dyn EditEntry<S, P, K>>) {}
}
#[doc(hidden)]
pub trait EditEntry<S: ApplicationSchema, P: ApplicationProgramDefinition<S>, K> {
    fn binding(&self) -> &'static str;
    fn take_admission_denial(
        &self,
    ) -> Option<crate::application_entry::WorthQueryPerformedMutationExecutionDenial>;
    fn intent(
        &self,
        context: &EnvelopeContext<'_, S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
    ) -> Result<
        ApplicationEditStageIntent,
        crate::application_entry::WorthQueryPerformedMutationExecutionDenial,
    >;
    fn retain_commit(&self);
    fn take_failure(
        &self,
        brand: &Arc<()>,
        outcome: WorthQueryApplicationUncommitted,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryApplicationUncommitted>;
    fn descriptor(
        &self,
    ) -> worth_query_declaration::facade::application_operation::ApplicationMutationBindingDescriptor;
    fn secondary(
        &self,
        context: &EnvelopeContext<'_, S>,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
    ) -> Result<CapturedAuthoredEditStage<S>, WorthQueryEditEnvelopeExecutionDenial>;
    fn execute_prefix(
        &self,
        context: &EnvelopeContext<'_, S>,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
        unseen: &UnseenAuthoredEnvelope<'_>,
        intent: ApplicationEditIntentIdentity,
        stages: Vec<CapturedAuthoredEditStage<S>>,
        brand: Arc<()>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial>;
}
#[doc(hidden)]
pub struct TypedEntry<S, I, R, E = (), KeyMode = WorthQuerySharedEditStageKey>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
{
    pub(super) execution: TypedEntryExecution<S, I, R>,
    source: E,
    key_mode: KeyMode,
    key: std::sync::OnceLock<
        Result<
            Arc<
                ApplicationEditEnvelopeKey<
                    <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
                >,
            >,
            ApplicationMutationIdentityDenial,
        >,
    >,
}

pub(super) struct TypedEntryExecution<S, I, R>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
{
    intent: I,
    controls: WorthQueryEditStageControls<S, I>,
    pub(super) values: stage_values::StageValues<
        <I::Binding as ApplicationMutationBinding<S>>::Result,
        <I::Binding as ApplicationMutationBinding<S>>::Denial,
    >,
    input: std::sync::OnceLock<
        ApplicationEncodedInput<<I::Binding as ApplicationMutationBinding<S>>::InputBinding>,
    >,
    marker: PhantomData<fn() -> R>,
    admission_denial:
        Arc<Mutex<Option<crate::application_entry::WorthQueryPerformedMutationExecutionDenial>>>,
    original: Mutex<Option<AuthoredEditStageAdmission<S, I::Binding>>>,
    commit_extension: Arc<
        Mutex<
            Option<crate::application_entry::mutation::commit_binding::WorthQueryCommitExtension>,
        >,
    >,
}

impl<S, I, R, E, KeyMode> TypedEntry<S, I, R, E, KeyMode>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
{
    pub(super) fn new(
        intent: I,
        source: E,
        controls: WorthQueryEditStageControls<S, I>,
        key_mode: KeyMode,
    ) -> Self {
        Self {
            source,
            key_mode,
            key: std::sync::OnceLock::new(),
            execution: TypedEntryExecution {
                intent,
                controls,
                values: Default::default(),
                input: std::sync::OnceLock::new(),
                marker: PhantomData,
                admission_denial: Arc::default(),
                original: Mutex::new(None),
                commit_extension: Arc::new(Mutex::new(None)),
            },
        }
    }
}
