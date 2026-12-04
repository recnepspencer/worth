//! Typed registry thunks borrow the original handler; no configured owner is copied.
use super::*;
use crate::domain_computation::primary_graph::application_contribution::{
    QueryRequestExecution, WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};
use crate::domain_computation::primary_graph::{
    handler::input_capture::CapturedMutationInput, handler::InstalledMutationHandlerRegistry,
};
use crate::equality_type_id::EqualityTypeId;
use worth_query_declaration::facade::application_operation::ApplicationMutationScopeBinding;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryApplicationProjection,
        WorthQueryInvariantEntityIdentity, WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_lineage::facade::handler_outcome::HandlerExecutionDenial,
};

type Scope<S, P> = <<Operation<S, P> as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<S>>::Scope;
type Op<S, P> = <Operation<S, P> as ApplicationMutationBinding<S>>::Operation;
type Capture<S, P> =
    for<'call, 'reader, 'runtime> fn(
        &'call WorthQueryPrimaryGraphApplicationRuntime<S>,
        &'call Input<S, P>,
        &'call mut WorthQueryApplicationOperationInvariantProjectionReader<
            'reader,
            'runtime,
            S,
            Op<S, P>,
        >,
        &'call WorthQueryInvariantEntityIdentity<S, Scope<S, P>>,
        &'call QueryRequestExecution<'call>,
        &'call [std::any::TypeId],
        InputCaptureAffinity,
    )
        -> HandlerResult<ErasedCapturedInputs<S, P>, Denial<S, P>>;
pub struct InputCaptureOwner<S, P>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    pub definition: EqualityTypeId,
    pub capture: Capture<S, P>,
    pub admit: super::super::execution::CaptureAdmission<S, P>,
}
impl<S, P> Copy for InputCaptureOwner<S, P>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
}
impl<S, P> Clone for InputCaptureOwner<S, P>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    fn clone(&self) -> Self {
        *self
    }
}

pub struct ErasedCapturedInputs<S, P>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    pub affinity: InputCaptureAffinity,
    value: Box<dyn CapturedInputsPayload<S, P>>,
    memory: Option<super::super::super::request_execution::QueryMemoryReservation>,
    context_use: crate::domain_computation::primary_graph::handler::DecisionContextUse,
}
impl<S, P> ErasedCapturedInputs<S, P>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    pub fn parents(&self) -> &[CapturedParent] {
        self.value.parents()
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        Box<dyn CapturedMutationInput<S, Operation<S, P>>>,
        Option<super::super::super::request_execution::QueryMemoryReservation>,
        crate::domain_computation::primary_graph::handler::DecisionContextUse,
    ) {
        (self.value, self.memory, self.context_use)
    }
}

impl<S, P> InputCaptureOwner<S, P>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    pub fn new<C, H>() -> Self
    where
        C: WorthQueryProducerInputCaptureDefinition<S, OutputFamily = P::OutputFamily>,
        H: WorthQueryProducerInputCaptureHandler<S, P, C>,
        super::super::ProducerSourceValue<S, P>:
            WorthQueryApplicationProjection<S, super::super::ProducerSourceQuery<S, P>>,
    {
        Self {
            definition: EqualityTypeId::of::<C>(),
            capture: capture::<S, P, C, H>,
            admit: super::super::execution::capture_producer_inputs::<S, P>,
        }
    }
}

fn foreign() -> HandlerExecutionDenial {
    HandlerExecutionDenial::new(WorthQueryOutputDemandDenial::new(
        WorthQueryOutputDemandDenialKind::ForeignDemand,
        "producer input owner",
    ))
}

fn capture<'call, 'reader, 'runtime, S, P, C, H>(
    runtime: &'call WorthQueryPrimaryGraphApplicationRuntime<S>,
    input: &'call Input<S, P>,
    reader: &'call mut WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        S,
        Op<S, P>,
    >,
    scope: &'call WorthQueryInvariantEntityIdentity<S, Scope<S, P>>,
    execution: &'call QueryRequestExecution<'call>,
    ports: &'call [std::any::TypeId],
    affinity: InputCaptureAffinity,
) -> HandlerResult<ErasedCapturedInputs<S, P>, Denial<S, P>>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
    C: WorthQueryProducerInputCaptureDefinition<S, OutputFamily = P::OutputFamily>,
    H: WorthQueryProducerInputCaptureHandler<S, P, C>,
{
    let Some(handler) = runtime
        .mutation_handlers
        .original_handler::<Operation<S, P>, H>()
    else {
        return HandlerResult::ExecutionDenied(foreign());
    };
    let mut loan = WorthQueryProducerInputReader::<S, Operation<S, P>, C>::new(
        reader, scope, execution, ports, affinity,
    );
    let result = handler.capture_inputs(input, &mut loan);
    let context_use = loan.context_use();
    match loan.complete_call(result) {
        HandlerResult::Completed(mut captured) => {
            let memory = captured._data_memory.take();
            HandlerResult::Completed(ErasedCapturedInputs {
                affinity: captured.affinity,
                value: Box::new(CapturedInputs::<S, P, C, H> {
                    captured,
                    producer: PhantomData,
                }),
                memory,
                context_use,
            })
        }
        HandlerResult::DomainDenied(cause) => HandlerResult::DomainDenied(cause),
        HandlerResult::ExecutionDenied(cause) => HandlerResult::ExecutionDenied(cause),
        HandlerResult::Cancelled => HandlerResult::Cancelled,
        HandlerResult::DeadlineExceeded => HandlerResult::DeadlineExceeded,
    }
}

trait CapturedInputsPayload<S, P>: CapturedMutationInput<S, Operation<S, P>>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    fn parents(&self) -> &[CapturedParent];
}

struct CapturedInputs<S, P, C, H>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
    C: WorthQueryProducerInputCaptureDefinition<S, OutputFamily = P::OutputFamily>,
    H: WorthQueryProducerInputCaptureHandler<S, P, C>,
{
    captured: WorthQueryCapturedProducerInputs<S, C, H::Captured>,
    producer: PhantomData<fn() -> P>,
}

impl<S, P, C, H> CapturedInputsPayload<S, P> for CapturedInputs<S, P, C, H>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
    C: WorthQueryProducerInputCaptureDefinition<S, OutputFamily = P::OutputFamily>,
    H: WorthQueryProducerInputCaptureHandler<S, P, C>,
{
    fn parents(&self) -> &[CapturedParent] {
        &self.captured.parents
    }
}

impl<S, P, C, H> CapturedMutationInput<S, Operation<S, P>> for CapturedInputs<S, P, C, H>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
    C: WorthQueryProducerInputCaptureDefinition<S, OutputFamily = P::OutputFamily>,
    H: WorthQueryProducerInputCaptureHandler<S, P, C>,
{
    fn prepare(
        self: Box<Self>,
        handlers: &InstalledMutationHandlerRegistry<S>,
        input: &Input<S, P>,
        reader: DecisionReader<'_, '_, '_, S, Operation<S, P>>,
    ) -> WorthQueryDecisionPlan<Decision<S, P>, Denial<S, P>> {
        let Some(handler) = handlers.original_handler::<Operation<S, P>, H>() else {
            return WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(foreign()));
        };
        handler.prepare_captured_decision_owned(input, self.captured, reader)
    }
}
