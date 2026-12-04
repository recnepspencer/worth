//! Typed late-stage authoring inside an ordered envelope's assembly round.
use super::*;
use crate::application_entry::mutation::envelope::stage_key::WorthQueryExplicitEditStageKey;
use worth_query_declaration::facade::application_program::ApplicationNoOutputGraph;
use worth_query_execution::facade::primary_graph::{
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};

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
    ) where
        I: ApplicationMutationIntent<S> + 'static,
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
        let program = self.program.clone();
        let context = &self.envelope.envelope.context;
        let principal = context.principal.clone();
        let scope = context.scope.clone();
        let branch = context.branch;
        let order = context.order;
        let select = Arc::new(select);
        self.envelope.envelope.stages.discovery = Some(Box::new(move |key| {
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
                let entry = entry::TypedEntry::<S, I, ApplicationNoOutputGraph, (), _>::new(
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
                Ok(Some(admitted.ordered(
                    &worth_query_execution::publication_boundary::program_publication_access(),
                )))
            })
        }));
    }
}
