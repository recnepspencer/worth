//! The framework lends member execution only from an advancement's wave.
use super::{Form, QueryRequestExecution};
use worth_execution::{CancellationToken, MonotonicDeadline};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

pub struct WaveRequestExecution<'authority> {
    execution: QueryRequestExecution<'authority>,
}
pub struct MemberRequestExecution<'authority> {
    execution: QueryRequestExecution<'authority>,
}
impl<'authority> QueryRequestExecution<'authority> {
    pub(super) fn descendant(&self, scope: Option<&WorthQueryRequestScope>) -> Self {
        let cancellation = scope.map_or_else(CancellationToken::new, |scope| {
            scope.cancellation().execution_token()
        });
        let deadline = scope.and_then(WorthQueryRequestScope::deadline);
        let form = match &self.form {
            Form::Leased {
                lease,
                policy,
                caller_serial,
            }
            | Form::Serial {
                lease,
                policy,
                caller_serial,
            } => Form::Leased {
                lease: lease
                    .as_ref()
                    .map(|lease| {
                        lease.controlled_child(cancellation.clone(), deadline.clone())
                    })
                    .map_err(|denial| *denial),
                policy: *policy,
                caller_serial: *caller_serial,
            },
        };
        Self {
            cancellation: scope.map_or_else(|| self.cancellation.clone(), |_| cancellation),
            deadline: MonotonicDeadline::meet_optional(self.deadline.clone(), deadline),
            declared_work: self.declared_work,
            certified_seed: self.certified_seed,
            form,
        }
    }
    pub fn wave(&self) -> WaveRequestExecution<'authority> {
        WaveRequestExecution {
            execution: self.descendant(None),
        }
    }
}
impl<'authority> WaveRequestExecution<'authority> {
    pub fn request(&self) -> &QueryRequestExecution<'_> {
        &self.execution
    }

    pub fn member(&self) -> MemberRequestExecution<'authority> {
        MemberRequestExecution {
            execution: self.execution.descendant(None),
        }
    }
}
impl MemberRequestExecution<'_> {
    pub fn request(&self) -> &QueryRequestExecution<'_> {
        &self.execution
    }
}

mod court_doors_for_test;
