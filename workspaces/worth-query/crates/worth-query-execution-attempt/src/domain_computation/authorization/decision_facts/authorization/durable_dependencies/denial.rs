//! Preserve the native wire owner's resource and control refusal at Query doors.
use crate::domain_computation::authorization::WorkflowApprovalRequestDecodingDenial as Decode;
use crate::domain_computation::primary_graph::workflow::actor;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Attempt;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial as Admission;
use worth_relational::facade::authorization::RelationalAuthorizationDependencyDenial as Native;

pub(super) fn decode(cause: Native) -> Decode {
    match cause {
        Native::Execution(cause) => Decode::Actor(Box::new(Attempt::relational_read_stopped(
            cause,
            "authorization durable dependency wire",
        ))),
        Native::Allocation(cause) => Decode::Actor(Box::new(actor::storage_denial(
            cause,
            "authorization durable dependency wire",
        ))),
        cause => Decode::Actor(Box::new(Attempt::approval_encoding_rejected(
            "authorization durable dependency wire",
            cause,
        ))),
    }
}

pub(super) fn admission(cause: Native) -> Admission {
    let subject = "authorization durable dependency wire";
    match cause {
        stop @ (Native::Execution(_) | Native::Allocation(_)) => {
            Admission::workflow_actor_native(actor::decoded_denial(decode(stop), subject))
        }
        cause => Admission::durable_dependencies_rejected(subject, cause),
    }
}
