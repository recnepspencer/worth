//! Typed late-stage authoring inside an ordered envelope's assembly round.
use super::*;
use crate::application_entry::mutation::envelope::stage_key::WorthQueryExplicitEditStageKey;
use worth_query_declaration::facade::application_program::ApplicationNoOutputGraph;
use worth_query_execution::facade::primary_graph::{
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};

/// The last selected stage's live slot. Discovery selects the next stage only
/// after its predecessor succeeds, so a refusal always belongs to this slot.
#[doc(hidden)]
pub struct WorthQueryDiscoveredEditStage<R, D>(Arc<Mutex<Option<AuthoredStageRunSlot<R, D>>>>);

impl<R, D> WorthQueryDiscoveredEditStage<R, D> {
    /// Move the handler's refusal out after an uncommitted envelope outcome.
    pub fn into_refusal(self) -> Option<Result<D, AuthoredStageExecutionCause>> {
        let run = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()?;
        let mut outcome = run
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match outcome.take()? {
            AuthoredStageRun::DomainDenied { denial, .. } => Some(Ok(denial)),
            AuthoredStageRun::ExecutionDenied(denial) => Some(Err(denial.cause)),
            candidate @ AuthoredStageRun::Candidate(_) => {
                *outcome = Some(candidate);
                None
            }
        }
    }
}

impl<S, P, K> WorthQueryRuntimeEditEnvelope<'_, '_, S, P, K>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
    K: Send + Sync + 'static,
{
    #[doc(hidden)]
    pub fn discover_stages<I>(
        &mut self,
        select: impl Fn(
                &AuthoredStageDiscoveryContext<'_, '_, '_, S>,
                AuthoredStageImage<'_>,
                usize,
            ) -> Result<
                Option<(
                    I,
                    <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
                )>,
                WorthQueryOutputDemandDenial,
            > + Send
            + Sync
            + 'static,
    ) -> WorthQueryDiscoveredEditStage<
        <I::Binding as ApplicationMutationBinding<S>>::Result,
        <I::Binding as ApplicationMutationBinding<S>>::Denial,
    >
    where
        I: ApplicationMutationIntent<S> + 'static,
        <I::Binding as ApplicationMutationBinding<S>>::Result: Send,
        <I::Binding as ApplicationMutationBinding<S>>::Denial: Send,
        (): super::super::source::EditStageSource<S, I>,
        entry::TypedEntry<
            S,
            I,
            ApplicationNoOutputGraph,
            (),
            WorthQueryExplicitEditStageKey<
                <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
            >,
        >: EditEntry<S, P, K>,
    {
        self.discover_stages_with_output_graph::<ApplicationNoOutputGraph, I>(select)
    }

    /// Discover stages after the single upfront stage of an ordered envelope.
    ///
    /// `R` is the output graph for each selected stage, as in `push_stage`.
    /// The selector receives the applied candidate and next stage ordinal.
    /// Return the next intent with its writer key, or `None` to finish.
    /// Required outputs settle in the same commit as the authored stages.
    /// Keyed replay uses the upfront intent and does not call the selector.
    pub fn discover_stages_with_output_graph<R, I>(
        &mut self,
        select: impl Fn(
                &AuthoredStageDiscoveryContext<'_, '_, '_, S>,
                AuthoredStageImage<'_>,
                usize,
            ) -> Result<
                Option<(
                    I,
                    <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
                )>,
                WorthQueryOutputDemandDenial,
            > + Send
            + Sync
            + 'static,
    ) -> WorthQueryDiscoveredEditStage<
        <I::Binding as ApplicationMutationBinding<S>>::Result,
        <I::Binding as ApplicationMutationBinding<S>>::Denial,
    >
    where
        I: ApplicationMutationIntent<S> + 'static,
        R: 'static,
        <I::Binding as ApplicationMutationBinding<S>>::Result: Send,
        <I::Binding as ApplicationMutationBinding<S>>::Denial: Send,
        (): super::super::source::EditStageSource<S, I>,
        entry::TypedEntry<
            S,
            I,
            R,
            (),
            WorthQueryExplicitEditStageKey<
                <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
            >,
        >: EditEntry<S, P, K>,
    {
        let latest = Arc::new(Mutex::new(None));
        let retained = Arc::clone(&latest);
        let program = self.program.clone();
        let context = &self.envelope.envelope.context;
        let principal = context.principal.clone();
        let scope = context.scope.clone();
        let branch = context.branch;
        let order = context.order;
        let select = Arc::new(select);
        self.envelope.envelope.stages.discovery = Some(Box::new(move |key| {
            let retained = Arc::clone(&retained);
            let key = Arc::clone(key);
            let select = Arc::clone(&select);
            let program = program.clone();
            let principal = principal.clone();
            let scope = scope.clone();
            Arc::new(move |stage, image, ordinal| {
                let Some((intent, writer_key)) = select(stage, image, ordinal)? else {
                    return Ok(None);
                };
                let context = EnvelopeContext {
                    application: program.runtime(),
                    principal: &principal,
                    scope: &scope,
                    branch,
                    order,
                };
                let entry = entry::TypedEntry::<S, I, R, (), _>::new(
                    intent,
                    (),
                    WorthQueryEditStageControls::default(),
                    WorthQueryExplicitEditStageKey::new(writer_key),
                );
                let refused = |detail: String| {
                    WorthQueryOutputDemandDenial::new(
                        WorthQueryOutputDemandDenialKind::AuthoredStageRefused {
                            ordinal,
                            binding: I::Binding::IDENTITY,
                        },
                        detail,
                    )
                };
                entry
                    .intent(&context, stage.phase(), &key, ordinal)
                    .map_err(|cause| refused(format!("{cause:?}")))?;
                let admitted = entry
                    .secondary(&context, &program, stage.phase(), &key, ordinal)
                    .map_err(|cause| refused(format!("{cause:?}")))?;
                *retained
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(Arc::clone(&entry.execution.values.run));
                Ok(Some(admitted.ordered(
                    &worth_query_execution::publication_boundary::program_publication_access(),
                )))
            })
        }));
        WorthQueryDiscoveredEditStage(latest)
    }
}
