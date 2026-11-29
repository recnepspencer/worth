//! Retain only continuation data that the fresh temporal owner consumes.
//! An indeterminate answer keeps the original World association the cold
//! consumer joined, or stays unclassified until World's readmission decides it.
use super::super::super::{
    query_obligations::{
        QueryConditionalDecision, QueryConditionalDecisionRecord as Record,
        QueryConditionalPosture as Posture, QueryObligationDenial,
    },
    WorthQueryPrimaryGraphApplicationRuntime,
};
use super::super::signal_decision_reentry::WorthQueryRetainedConditionalWake;
use crate::domain_computation::primary_graph::conditional_operation::signal_decision_reentry::ConditionalWakeProgress as Progress;

pub(in crate::domain_computation::primary_graph::conditional_operation) fn flush_record<
    Schema: worth_query_installation::facade::ApplicationSchema,
>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    request: &worth_execution::ExecutionRequest<'_, '_>,
    wake: &mut WorthQueryRetainedConditionalWake,
) -> Result<(), QueryObligationDenial> {
    use super::super::signal_decision_reentry::{
        WorthQueryConditionalContinuationIdentity as Continuation,
        WorthQueryRetainedConditionalDecision as Decision,
    };
    let Some(Continuation {
        key,
        intent,
        product,
    }) = wake.continuation_identity
    else {
        return Ok(());
    };
    let Some(support) = runtime.installed_program_support() else {
        wake.continuation_identity = None;
        wake.original_retry_finish_confirmed = None;
        return Ok(());
    };
    let history = support.lifecycle();
    if !history.has_medium() {
        if wake.original_retry_finish_confirmed.is_some() {
            wake.continuation_identity = None;
            wake.original_retry_finish_confirmed = None;
        }
        return Ok(());
    }
    match wake.original_retry_finish_confirmed {
        Some(true) => {
            // World settlement and durable `Finish` were already confirmed via
            // `retry_original_key`; never republish `Retain`.
            wake.continuation_identity = None;
            wake.original_retry_finish_confirmed = None;
            return Ok(());
        }
        Some(false) => {
            // World already resolved the original via `retry_original_key`,
            // but durable `Finish` was refused; retry `Finish` (never `Retain`)
            // and clear continuation identity only once durable `Finish` confirms.
            if runtime.take_refuse_next_decision_publication() {
                return Err(QueryObligationDenial::PublicationUnresolved);
            }
            history.record_conditional_decision(request, Record::Finish { key, intent })?;
            wake.continuation_identity = None;
            wake.original_retry_finish_confirmed = Some(true);
            return Ok(());
        }
        None => {}
    }
    let already_indeterminate = history.is_indeterminate(&key);
    let posture = match &mut wake.decision {
        Decision::Evaluated(_, Progress::CleanupRequired(cleanup)) => {
            let identity = cleanup
                .obligation_identity()
                .ok_or(QueryObligationDenial::UnknownObligation)?;
            if cleanup.pending_kind().is_none()
                && history.settle_managed_cleanup_discharge(request, identity)?
            {
                cleanup.acknowledge_logical_discharge();
                if !already_indeterminate {
                    wake.continuation_identity = None;
                }
                return Ok(());
            }
            if already_indeterminate {
                return Ok(());
            }
            Posture::CleanupRequired(identity)
        }
        Decision::Evaluated(_, Progress::Retryable(_)) => {
            if already_indeterminate {
                return Ok(());
            }
            Posture::Retryable
        }
        Decision::Evaluated(_, Progress::CommitRetryable(_)) => {
            if already_indeterminate {
                return Ok(());
            }
            Posture::CommitRetryable
        }
        Decision::Evaluated(_, Progress::ProductStale(_)) => {
            if already_indeterminate {
                return Ok(());
            }
            Posture::ProductStale
        }
        Decision::Evaluated(_, Progress::Indeterminate(_)) => {
            Posture::Indeterminate(history.retained_indeterminate_original(&key))
        }
        Decision::Evaluated(_, Progress::Committed(_))
        | Decision::Evaluated(_, Progress::AlreadyCommitted(_))
        | Decision::Evaluated(_, Progress::RetiredNoEffect) => {
            if runtime.take_refuse_next_decision_publication() {
                return Err(QueryObligationDenial::PublicationUnresolved);
            }
            history.record_conditional_decision(request, Record::Finish { key, intent })?;
            wake.continuation_identity = None;
            return Ok(());
        }
        Decision::Evaluated(_, Progress::Eligible)
        | Decision::Evaluated(_, Progress::Suppressed)
        | Decision::Evaluated(_, Progress::Deferred)
        | Decision::Evaluated(_, Progress::PreparationPending(_))
        | Decision::Evaluated(_, Progress::PreparationRefused(_))
        | Decision::Evaluated(_, Progress::ProductUnpublished(_, _))
        | Decision::Evaluated(_, Progress::NoEffect(_))
        | Decision::Evaluated(_, Progress::ExecutionControlRetryable(_))
        | Decision::Evaluated(_, Progress::Backpressured(_))
        | Decision::Evaluated(_, Progress::TerminalFailure(_))
        | Decision::Evaluated(_, Progress::ControlStopped(_))
        | Decision::InterruptedDuringReentry
        | Decision::Failed(_) => return Ok(()),
    };
    let product = product.ok_or(QueryObligationDenial::ForeignHome)?;
    if runtime.take_refuse_next_decision_publication() {
        return Err(QueryObligationDenial::PublicationUnresolved);
    }
    history.record_conditional_decision(
        request,
        Record::Retain(QueryConditionalDecision {
            key,
            intent,
            product,
            posture,
        }),
    )?;
    Ok(())
}
