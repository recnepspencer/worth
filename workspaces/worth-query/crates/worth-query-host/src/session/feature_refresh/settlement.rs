//! Author one ordered edit envelope and give each discovered refresh its stage.
use std::sync::{Arc, Mutex, PoisonError};
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationAdmissionBinding, ApplicationMutationScopeResolution,
    NoApplicationMutationSource,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};
use worth_query_publication::facade::application_entry::WorthQueryBindingAdmission;
use worth_query_publication::facade::application_entry::{
    AuthoredStageExecutionCause, WorthQueryDiscoveredEditStage, WorthQueryEditEnvelopeOutcome,
    WorthQueryEditStageToken, WorthQueryExplicitEditStageKey, WorthQueryRuntimeEditEnvelope,
};
use worth_query_publication::facade::host_integration::{
    AuthoredStageDiscoveryContext, AuthoredStageImage,
};

use super::schedule::FeatureImages;
use super::*;
use crate::session::{
    auto_key::durable_branch_seed_in_advancement, WorthQueryAutoIdempotencyKey,
    WorthQueryHostSession,
};
use worth_query_declaration::facade::application_program::ApplicationNoOutputGraph;

type Envelope<'a, 'p, S, P> = WorthQueryRuntimeEditEnvelope<'a, 'p, S, P, [u8; 32]>;
type ResultOf<S, I> = <Binding<S, I> as ApplicationMutationBinding<S>>::Result;
type StageToken<S, I> = WorthQueryEditStageToken<ResultOf<S, I>, Denied<S, I>>;

pub trait WorthQuerySessionIntent<S: ApplicationSchema>:
    ApplicationMutationIntent<S> + Sized
{
    #[doc(hidden)]
    fn author<P: ApplicationProgramDefinition<S>>(
        self,
        envelope: &mut Envelope<'_, '_, S, P>,
        seed: [u8; 32],
    ) -> StageToken<S, Self>;

    #[doc(hidden)]
    fn discover<P: ApplicationProgramDefinition<S>>(
        envelope: &mut Envelope<'_, '_, S, P>,
        seed: [u8; 32],
        select: impl Fn(
                &AuthoredStageDiscoveryContext<'_, '_, '_, S>,
                AuthoredStageImage<'_>,
                usize,
            ) -> Result<Option<Self>, WorthQueryOutputDemandDenial>
            + Send
            + Sync
            + 'static,
    ) -> WorthQueryDiscoveredEditStage<ResultOf<S, Self>, Denied<S, Self>>;
}

impl<S, I> WorthQuerySessionIntent<S> for I
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    I::Binding: ApplicationMutationBinding<S, SourceExpectation = NoApplicationMutationSource>
        + ApplicationMutationAdmissionBinding<S>,
    <I::Binding as ApplicationMutationAdmissionBinding<S>>::Admission:
        WorthQueryBindingAdmission<S, I::Binding>,
    <I::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey:
        WorthQueryAutoIdempotencyKey + Send + Sync,
    ResultOf<S, I>: Send,
    Denied<S, I>: Send,
    <I::Binding as ApplicationMutationBinding<S>>::ScopeBinding: ApplicationMutationScopeResolution<
        S,
        <I::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
    >,
{
    fn author<P: ApplicationProgramDefinition<S>>(
        self,
        envelope: &mut Envelope<'_, '_, S, P>,
        seed: [u8; 32],
    ) -> StageToken<S, Self> {
        let key =
            <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey::derive_auto_key(seed, 0);
        envelope.push_stage_with_key::<ApplicationNoOutputGraph, _, (), _>(
            self,
            (),
            Default::default(),
            WorthQueryExplicitEditStageKey::new(key),
        )
    }

    fn discover<P: ApplicationProgramDefinition<S>>(
        envelope: &mut Envelope<'_, '_, S, P>,
        seed: [u8; 32],
        select: impl Fn(
                &AuthoredStageDiscoveryContext<'_, '_, '_, S>,
                AuthoredStageImage<'_>,
                usize,
            ) -> Result<Option<Self>, WorthQueryOutputDemandDenial>
            + Send
            + Sync
            + 'static,
    ) -> WorthQueryDiscoveredEditStage<ResultOf<S, Self>, Denied<S, Self>> {
        envelope.discover_stages(move |stage, image, ordinal| {
            select(stage, image, ordinal).map(|selected| selected.map(|intent| {
                let key = <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey::derive_auto_key(seed, ordinal as u64);
                (intent, key)
            }))
        })
    }
}

pub(super) fn run<S, P, F, I>(
    fork: &WorthQueryHostSession<'_, S, P>,
    hints: BTreeSet<FeatureKeyValue<S, F>>,
    edit: I,
) -> Result<(Committed<S, I>, Vec<FeatureKeyValue<S, F>>), Denial<S, F, I>>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
    F: WorthQueryFeatureRefresh<S, Refresh: WorthQuerySessionIntent<S>>,
    I: WorthQuerySessionIntent<S>,
    FeatureKeyValue<S, F>: Ord + Clone + Send + Sync + 'static,
    OutputValue<S, F>: PartialEq + Send + Sync + 'static,
    Denial<S, F, I>: Send + 'static,
{
    use WorthQueryFeatureRefreshDenial as Refused;
    let scope = fork.fresh_scope();
    let principal = fork.call_principal().into_owned();
    let graph = fork.home.graph_runtime();
    let branch = fork.branch();
    let lease = fork.open_lease(&scope).map_err(|cause| {
        Refused::Envelope(WorthQueryEditEnvelopeExecutionDenial::from_advancement(
            P::IDENTITY.as_str(),
            cause,
        ))
    })?;
    let allocation = worth_execution::ExecutionAllocationPolicy::Execution(&lease);
    let state = Arc::new(Mutex::new(None));
    let refusal = Arc::new(Mutex::new(None));
    let (outcome, token, discovered) = graph.with_funded_application_completion(&scope, allocation, |phase| {
        let seed = durable_branch_seed_in_advancement(graph, branch, &phase)
            .map_err(|cause| Refused::Edit(WorthQuerySessionRunDenial::from(
                worth_query_publication::facade::application_entry::WorthQueryApplicationRequestMutationDenial::ProductSelection(cause),
            )))?;
        let request = fork.request_as(&principal, &scope);
        let mut stages = request.edit_envelope().ordered().idempotency(seed)
            .runtime_stages(fork.home.runtime());
        let token = edit.author(&mut stages, seed);
        let (shared, denied) = (Arc::clone(&state), Arc::clone(&refusal));
        let principal = principal.clone();
        let scope = scope.clone();
        let discovered = F::Refresh::discover(&mut stages, seed, move |stage, image, ordinal| {
            let images = FeatureImages { stage, image, principal: &principal, scope: &scope, branch };
            let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
            let choose = (|| {
                if ordinal == 1 {
                    *state = Some(images.schedule::<F, I>(&hints)?);
                }
                images.next_refresh::<F, I>(state.as_mut().expect("discovery starts with the edit"))
            })();
            choose.map(|key| key.map(F::refresh)).map_err(|cause| {
                *denied.lock().unwrap_or_else(PoisonError::into_inner) = Some(cause);
                WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::ForeignSource, "feature schedule refused",
                )
            })
        });
        Ok::<_, Denial<S, F, I>>((stages.execute_performed_in_advancement(&phase), token, discovered))
    }).map_err(|cause| {
        Refused::Envelope(WorthQueryEditEnvelopeExecutionDenial::from_advancement(P::IDENTITY.as_str(), cause))
    })??;
    if let Some(cause) = refusal
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        return Err(cause);
    }
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner).take();
    let typed_denial = |uncommitted| {
        if let Some(feature) = state.as_mut().and_then(|schedule| {
            schedule
                .pending
                .take()
                .map(|(key, _)| key)
                .or_else(|| schedule.refreshed.pop())
        }) {
            let cause = match discovered.into_refusal() {
                Some(Ok(denial)) => WorthQuerySessionRunDenial::DomainDenied(Box::new(denial)),
                Some(Err(AuthoredStageExecutionCause::Cancelled)) => {
                    WorthQuerySessionRunDenial::Cancelled
                }
                Some(Err(AuthoredStageExecutionCause::DeadlineExceeded)) => {
                    WorthQuerySessionRunDenial::DeadlineExceeded
                }
                _ => WorthQuerySessionRunDenial::Uncommitted(Box::new(uncommitted)),
            };
            Refused::Refresh { feature, cause }
        } else {
            Refused::Edit(WorthQuerySessionRunDenial::Uncommitted(Box::new(
                uncommitted,
            )))
        }
    };
    match outcome.map_err(Refused::Envelope)? {
        WorthQueryEditEnvelopeOutcome::Committed(receipt) => {
            let (receipt, result) = receipt
                .into_stage_result(token)
                .expect("the completed edit owns its prefix result");
            let refreshed = state
                .expect("publication requires a complete schedule")
                .refreshed;
            Ok((WorthQuerySessionCommit { receipt, result }, refreshed))
        }
        WorthQueryEditEnvelopeOutcome::Uncommitted(cause) => Err(typed_denial(cause)),
        WorthQueryEditEnvelopeOutcome::DomainDenied(cause) => Err(Refused::Edit(
            WorthQuerySessionRunDenial::DomainDenied(Box::new(
                cause
                    .into_stage_denial(token)
                    .expect("the refusing edit owns its denial"),
            )),
        )),
        WorthQueryEditEnvelopeOutcome::AlreadyCommitted(receipt) => Err(Refused::Edit(
            WorthQuerySessionRunDenial::AlreadyCommitted(Box::new(receipt)),
        )),
        WorthQueryEditEnvelopeOutcome::RecoveredCommitted(receipt) => Err(Refused::Edit(
            WorthQuerySessionRunDenial::RecoveredCommitted(receipt),
        )),
        WorthQueryEditEnvelopeOutcome::Cancelled { .. } => {
            Err(Refused::Edit(WorthQuerySessionRunDenial::Cancelled))
        }
        WorthQueryEditEnvelopeOutcome::DeadlineExceeded { .. } => {
            Err(Refused::Edit(WorthQuerySessionRunDenial::DeadlineExceeded))
        }
        WorthQueryEditEnvelopeOutcome::StageExecutionDenied(cause) => {
            Err(typed_denial(cause.into_commit_outcome()))
        }
        other => Err(Refused::Settlement(other)),
    }
}
