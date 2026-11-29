//! Heterogeneous command custody retains the original typed owner inside Host.
use super::*;
use std::{any::Any, fmt};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitReceipt, WorthQueryRecoveredApplicationCommitReceipt,
};

/// One command from an application's installed program, with its action type hidden.
#[must_use = "resume the original command or explicitly drop its custody"]
pub struct WorthQueryAnySourceCustody<S, P> {
    owner: Box<dyn Any>,
    dispatch: CustodyDispatch<S, P>,
    // The boxed state can advance only when consumed by this dispatch.
    phase: WorthQuerySourceCustodyPhase,
    durable_original: Option<ProgramSupportObligationIdentity>,
}

type CloseCustody<S, P> = std::result::Result<
    WorthQuerySourceCustodyWithdrawal,
    (
        WorthQueryAnySourceCustody<S, P>,
        WorthQueryOperationCloseDenial,
    ),
>;

struct CustodyDispatch<S, P> {
    resume: fn(
        WorthQueryAnySourceCustody<S, P>,
        &WorthQueryProgramApplicationRuntime<S, P>,
        &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> WorthQueryAnySourceCustodyStep<S, P>,
    close: fn(
        WorthQueryAnySourceCustody<S, P>,
        &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> CloseCustody<S, P>,
}

/// The same native outcome the typed custody runner produced.
#[must_use = "a pending step owns the original command"]
pub enum WorthQueryAnySourceCustodyStep<S, P> {
    Committed {
        closed: WorthQueryClosedOperation,
        evidence: WorthQueryAnySourceCompletion,
    },
    Declined {
        closed: WorthQueryClosedOperation,
        evidence: WorthQueryAnyTerminalSourceEvidence,
    },
    Pending {
        custody: WorthQueryAnySourceCustody<S, P>,
        cause: WorthQuerySourceCustodyPending,
    },
}

impl<S: 'static, P: 'static> WorthQueryAnySourceCustody<S, P> {
    /// Descriptive lifecycle phase of the erased owner.
    /// Grants no admission, execution, or discharge authority.
    pub fn phase(&self) -> WorthQuerySourceCustodyPhase {
        self.phase
    }

    /// Descriptive identity of the retained durable original, if one is currently held.
    /// Grants no admission or discharge authority.
    pub fn durable_original_identity(&self) -> Option<ProgramSupportObligationIdentity> {
        self.durable_original
    }

    /// Descriptive check for whether the erased owner currently holds an undischarged durable
    /// original. Grants no admission or discharge authority.
    pub fn has_durable_original(&self) -> bool {
        self.durable_original.is_some()
    }

    pub fn resume(
        self,
        runtime: &WorthQueryProgramApplicationRuntime<S, P>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> WorthQueryAnySourceCustodyStep<S, P> {
        (self.dispatch.resume)(self, runtime, request)
    }

    /// Lawfully closes an unexecuted retained or described command without executing it,
    /// discharging its durable original. If the command is already in a post-execution phase or
    /// close refuses, returns `Err((self, denial))` with the exact erased owner intact.
    pub fn close_unexecuted(
        self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> std::result::Result<
        WorthQuerySourceCustodyWithdrawal,
        (Self, WorthQueryOperationCloseDenial),
    > {
        (self.dispatch.close)(self, request)
    }
}

impl<S, P> WorthQueryAnySourceCustody<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    /// Recovers the exact typed custody owner when `I` and `A` match, or returns `Err(self)`
    /// preserving the exact erased owner on mismatch.
    pub fn try_into_typed<I, A>(
        self,
    ) -> std::result::Result<WorthQuerySourceCustody<S, I, P, A>, Self>
    where
        I: WorthQuerySourceMutation<S> + 'static,
        A: WorthQuerySourceCompletionAction<S, I::Binding> + 'static,
    {
        self.downcast()
    }

    fn downcast<T: Any>(self) -> std::result::Result<T, Self> {
        match self.owner.downcast::<T>() {
            Ok(owner) => Ok(*owner),
            Err(owner) => Err(Self { owner, ..self }),
        }
    }
}

impl<S, I, P, A> WorthQuerySourceCustody<S, I, P, A>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
    I: WorthQuerySourceMutation<S> + 'static,
    A: WorthQuerySourceCompletionAction<S, I::Binding> + 'static,
    WorthQueryTerminalSourceEvidence<S, I>: fmt::Debug,
{
    /// Stores different installed actions behind one move-only command type.
    pub fn erase(self) -> WorthQueryAnySourceCustody<S, P> {
        WorthQueryAnySourceCustody {
            phase: self.phase(),
            durable_original: self.durable_original_identity(),
            owner: Box::new(self),
            dispatch: CustodyDispatch {
                resume: Self::resume_erased,
                close: Self::close_erased,
            },
        }
    }
}

impl<S, I, P, A> WorthQuerySourceCustodyStep<S, I, P, A>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
    I: WorthQuerySourceMutation<S> + 'static,
    A: WorthQuerySourceCompletionAction<S, I::Binding> + 'static,
    WorthQueryTerminalSourceEvidence<S, I>: fmt::Debug,
{
    /// Erases a typed custody step while preserving its exact settled evidence or pending owner.
    pub fn erase(self) -> WorthQueryAnySourceCustodyStep<S, P> {
        match self {
            Self::Committed { closed, evidence } => WorthQueryAnySourceCustodyStep::Committed {
                closed,
                evidence: WorthQueryAnySourceCompletion::erase(evidence),
            },
            Self::Declined { closed, evidence } => WorthQueryAnySourceCustodyStep::Declined {
                closed,
                evidence: WorthQueryAnyTerminalSourceEvidence::erase(evidence),
            },
            Self::Pending { custody, cause } => WorthQueryAnySourceCustodyStep::Pending {
                custody: custody.erase(),
                cause,
            },
        }
    }
}

trait ErasedCustody<S, P>: Any {
    fn resume_erased(
        owner: WorthQueryAnySourceCustody<S, P>,
        runtime: &WorthQueryProgramApplicationRuntime<S, P>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> WorthQueryAnySourceCustodyStep<S, P>;

    fn close_erased(
        owner: WorthQueryAnySourceCustody<S, P>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> CloseCustody<S, P>;
}

impl<S, I, P, A> ErasedCustody<S, P> for WorthQuerySourceCustody<S, I, P, A>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
    I: WorthQuerySourceMutation<S> + 'static,
    A: WorthQuerySourceCompletionAction<S, I::Binding> + 'static,
    WorthQueryTerminalSourceEvidence<S, I>: fmt::Debug,
{
    fn resume_erased(
        owner: WorthQueryAnySourceCustody<S, P>,
        runtime: &WorthQueryProgramApplicationRuntime<S, P>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> WorthQueryAnySourceCustodyStep<S, P> {
        match owner.downcast::<Self>() {
            Ok(owner) => owner.resume(runtime, request).erase(),
            Err(custody) => WorthQueryAnySourceCustodyStep::Pending {
                custody,
                cause: WorthQuerySourceCustodyPending::Close(
                    WorthQueryOperationCloseDenial::NativeObligationRetained,
                ),
            },
        }
    }

    fn close_erased(
        owner: WorthQueryAnySourceCustody<S, P>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> CloseCustody<S, P> {
        match owner.downcast::<Self>() {
            Ok(owner) => owner
                .close_unexecuted(request)
                .map_err(|(custody, denial)| (custody.erase(), denial)),
            Err(owner) => Err((
                owner,
                WorthQueryOperationCloseDenial::NativeObligationRetained,
            )),
        }
    }
}

/// Owned completion with the original result and receipt provenance intact.
pub struct WorthQueryAnySourceCompletion {
    evidence: Box<dyn Any>,
    live: fn(&dyn Any) -> Option<&WorthQueryApplicationCommitReceipt>,
    recorded: fn(&dyn Any) -> Option<&WorthQueryRecoveredApplicationCommitReceipt>,
}

impl WorthQueryAnySourceCompletion {
    fn erase<T: 'static>(evidence: WorthQuerySourceCompletion<T>) -> Self {
        Self {
            evidence: Box::new(evidence),
            live: |evidence| {
                evidence
                    .downcast_ref::<WorthQuerySourceCompletion<T>>()?
                    .live_receipt()
            },
            recorded: |evidence| {
                evidence
                    .downcast_ref::<WorthQuerySourceCompletion<T>>()?
                    .recorded_receipt()
            },
        }
    }

    pub fn evidence<T: 'static>(&self) -> Option<&WorthQuerySourceCompletion<T>> {
        self.evidence.downcast_ref()
    }

    pub fn into_evidence<T: 'static>(
        self,
    ) -> std::result::Result<WorthQuerySourceCompletion<T>, Self> {
        match self.evidence.downcast::<WorthQuerySourceCompletion<T>>() {
            Ok(evidence) => Ok(*evidence),
            Err(evidence) => Err(Self {
                evidence,
                live: self.live,
                recorded: self.recorded,
            }),
        }
    }

    pub fn live_receipt(&self) -> Option<&WorthQueryApplicationCommitReceipt> {
        (self.live)(self.evidence.as_ref())
    }

    pub fn recorded_receipt(&self) -> Option<&WorthQueryRecoveredApplicationCommitReceipt> {
        (self.recorded)(self.evidence.as_ref())
    }
}

/// Owned terminal evidence with the original typed refusal available by downcast.
pub struct WorthQueryAnyTerminalSourceEvidence {
    evidence: Box<dyn Any>,
    summary: crate::refusal_summary::WorthQueryRefusalSummary,
    format_evidence: fn(&dyn Any, &mut fmt::Formatter<'_>) -> fmt::Result,
}

impl fmt::Debug for WorthQueryAnyTerminalSourceEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        (self.format_evidence)(self.evidence.as_ref(), formatter)
    }
}

impl WorthQueryAnyTerminalSourceEvidence {
    /// Classifies the typed stop for end users before its type is erased.
    fn erase<S, I>(evidence: WorthQueryTerminalSourceEvidence<S, I>) -> Self
    where
        S: ApplicationSchema + 'static,
        I: ApplicationMutationIntent<S> + 'static,
        WorthQueryTerminalSourceEvidence<S, I>: fmt::Debug,
    {
        use crate::refusal_summary::WorthQueryUserFacingRefusal as _;
        Self {
            summary: evidence.user_summary(),
            evidence: Box::new(evidence),
            format_evidence: |evidence, formatter| {
                let evidence = evidence
                    .downcast_ref::<WorthQueryTerminalSourceEvidence<S, I>>()
                    .ok_or(fmt::Error)?;
                fmt::Debug::fmt(evidence, formatter)
            },
        }
    }

    pub(crate) fn summary(&self) -> &crate::refusal_summary::WorthQueryRefusalSummary {
        &self.summary
    }

    pub fn evidence<S: ApplicationSchema, I: ApplicationMutationIntent<S> + 'static>(
        &self,
    ) -> Option<&WorthQueryTerminalSourceEvidence<S, I>> {
        self.evidence.downcast_ref()
    }

    pub fn into_evidence<S: ApplicationSchema, I: ApplicationMutationIntent<S> + 'static>(
        self,
    ) -> std::result::Result<WorthQueryTerminalSourceEvidence<S, I>, Self> {
        match self
            .evidence
            .downcast::<WorthQueryTerminalSourceEvidence<S, I>>()
        {
            Ok(evidence) => Ok(*evidence),
            Err(evidence) => Err(Self {
                evidence,
                summary: self.summary,
                format_evidence: self.format_evidence,
            }),
        }
    }
}
