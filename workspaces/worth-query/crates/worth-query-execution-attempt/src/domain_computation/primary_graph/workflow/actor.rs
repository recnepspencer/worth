//! Native admission is the only author of canonical workflow actors.
pub mod dependencies;
pub mod encoding;
pub mod ending;
pub mod record;
pub mod revision_transport;
pub use dependencies::WorkflowActorDependencies;

pub fn storage_denial(
    cause: worth_execution::ExecutionAllocationDenial,
    subject: &str,
) -> worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial {
    worth_query_execution_contracts::facade::StoreDenial::Allocation(cause)
        .into_attempt_denial(subject)
}

/// Native JSON transport admission, with no actor, permission or policy choice.
#[derive(Debug)]
pub struct ActorCodecFunding {
    _payload: std::sync::Arc<crate::domain_computation::primary_graph::application_attempt::fact::payload::CodecPayloadReservation>,
}
pub fn fund_actor_codec(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    bytes: usize,
) -> Result<
    std::sync::Arc<ActorCodecFunding>,
    worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
> {
    use crate::domain_computation::primary_graph::{
        application_attempt::{
            fact::payload::CodecPayloadReservation, retained_decision_facts::StorageControl,
        },
        application_checkpoint::facts,
    };
    encoding::check_live(execution)?;
    let payload = CodecPayloadReservation::admit(
        StorageControl::new(execution.allocation_policy(), None),
        bytes,
    )
    .map_err(|cause| {
        use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
        use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;
        let subject = "workflow actor JSON payload";
        match cause {
            facts::FactDecodeDenial::Execution(cause) => {
                Denial::relational_read_stopped(cause, subject)
            }
            facts::FactDecodeDenial::Retention(cause) => cause.into_attempt_denial(subject),
            facts::FactDecodeDenial::Format(_) => {
                Denial::new(Kind::InvalidAuthoritativeValue, subject)
            }
        }
    })?;
    encoding::check_live(execution)?;
    Ok(std::sync::Arc::new(ActorCodecFunding { _payload: payload }))
}

pub fn decoded_denial(
    cause: crate::domain_computation::authorization::WorkflowApprovalRequestDecodingDenial,
    subject: &str,
) -> worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial {
    use crate::domain_computation::authorization::WorkflowApprovalRequestDecodingDenial as Cause;
    match cause {
        Cause::Actor(cause) => *cause,
        Cause::Json(cause) => worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial::approval_encoding_rejected(subject, cause),
        Cause::InvalidRequest => worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial::new(
            worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::InvalidAuthoritativeValue, subject),
    }
}
