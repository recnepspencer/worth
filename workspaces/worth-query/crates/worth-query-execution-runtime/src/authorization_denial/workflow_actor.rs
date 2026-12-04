//! Keep the original native source/storage stop behind the admission refusal.
use super::*;
use crate::application_attempt_denial::WorthQueryApplicationAttemptDenial as NativeDenial;
use std::sync::Arc;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as NativeKind;
#[derive(Clone, Debug)]
pub(super) struct WorkflowActorNativeDenial(Arc<NativeDenial>);
impl PartialEq for WorkflowActorNativeDenial {
    fn eq(&self, other: &Self) -> bool {
        // This is equality of the actor observation refusal, not of its storage.
        self.0.kind() == other.0.kind()
            && self.0.subject() == other.0.subject()
            && self.0.relational_execution_cause() == other.0.relational_execution_cause()
    }
}
impl Eq for WorkflowActorNativeDenial {}
impl WorthQueryOperationAuthorizationDenial {
    pub fn workflow_actor_native(cause: NativeDenial) -> Self {
        use worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind as Control;
        let kind = match cause.kind() {
            NativeKind::Cancelled => {
                WorthQueryOperationAuthorizationDenialKind::Stopped(Err(Control::Cancelled))
            }
            NativeKind::DeadlineExceeded => {
                WorthQueryOperationAuthorizationDenialKind::Stopped(Err(Control::TimedOut))
            }
            NativeKind::ExecutionRequest(kind) => {
                WorthQueryOperationAuthorizationDenialKind::Stopped(Ok(kind))
            }
            NativeKind::AllocationDenied
            | NativeKind::RetainedSourceStorageDenied
            | NativeKind::DecisionFactBudgetExceeded => {
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::WorkflowActorEvidenceUnavailable,
                )
            }
            _ => WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::WorkflowActorSourceInvalid,
            ),
        };
        let mut denial = Self::new(kind, cause.subject());
        denial.workflow_actor_cause = Some(WorkflowActorNativeDenial(Arc::new(cause)));
        denial
    }
    /// The original native selection or storage denial, when admission stopped there.
    pub fn workflow_actor_source_denial(&self) -> Option<&NativeDenial> {
        self.workflow_actor_cause
            .as_ref()
            .map(|cause| cause.0.as_ref())
    }
}

impl worth_execution::ChargedBytes for WorkflowActorNativeDenial {
    fn additional_charged_bytes(&self) -> u64 {
        // Arc retains the native value and its nested payload through every clone.
        (worth_foundational::allocation_layout::arc_bytes::<NativeDenial>()
            .expect("sized Arc layout") as u64)
            .saturating_add(worth_execution::ChargedBytes::additional_charged_bytes(
                self.0.as_ref(),
            ))
    }
}
