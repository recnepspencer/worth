//! Cleanup borrows the original request's bounded native checkpoint before effects.
use super::*;
use crate::domain_computation::primary_graph::application_contribution::execution_denial;
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use worth_execution::ExecutionWorkCeiling;

impl WorthQueryProductBranchOwnerCleanup {
    pub fn retry(
        self,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryProductBranchOwnerCleanupFailure,
    > {
        let mut retirements = OwnerCleanupRetirements::default();
        self.retry_with_retirements(&mut retirements)
    }

    pub fn retry_with_retirements(
        self,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryProductBranchOwnerCleanupFailure,
    > {
        self.with_retry_request(None, |execution| {
            self.retry_admitted(execution, retirements)
        })
        .and_then(|outcome| outcome)
        .map_err(|denial| self.failure(denial))
    }

    pub(crate) fn with_retry_request<R>(
        &self,
        scope: Option<
            &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        >,
        body: impl FnOnce(&worth_execution::ExecutionRequest<'_, '_>) -> R,
    ) -> Result<R, WorthQueryProductBranchOwnerCleanupDenial> {
        use worth_query_admission::facade::authenticated_principal::{
            WorthQueryCancellationSource, WorthQueryRequestScope,
        };
        let default_scope;
        let scope = match scope {
            Some(scope) => scope,
            None => {
                default_scope = WorthQueryRequestScope::new(
                    None,
                    WorthQueryCancellationSource::new().token(),
                    self.runtime.fields().clock.clone(),
                );
                &default_scope
            }
        };
        self.runtime
            .with_request_advancement_retaining(scope, true, |phase| {
                self.execution_for(&phase)
                    .map(|request| body(&request))
                    .map_err(WorthQueryProductBranchOwnerCleanupDenial::Execution)
            })
            .map_err(WorthQueryProductBranchOwnerCleanupDenial::Execution)?
    }

    pub fn retry_in_advancement(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryProductBranchOwnerCleanupFailure,
    > {
        let mut retirements = OwnerCleanupRetirements::default();
        let execution = match self.execution_for(phase) {
            Ok(request) => request,
            Err(denial) => {
                return Err(
                    self.failure(WorthQueryProductBranchOwnerCleanupDenial::Execution(denial))
                )
            }
        };
        self.retry_in_request_with_retirements(&execution, &mut retirements)
    }

    pub fn execution_for<'scope>(
        &self,
        phase: &WorthQueryAdvancementPhase<'scope>,
    ) -> Result<
        worth_execution::ExecutionRequest<'scope, 'scope>,
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    > {
        let execution = phase.checked_execution_request_for(&self.runtime)?;
        execution
            .check_live()
            .map_err(execution_denial::advancement_checkpoint_stop)?;
        Ok(execution)
    }

    pub fn retry_in_request_with_retirements(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryProductBranchOwnerCleanupFailure,
    > {
        self.retry_admitted(execution, retirements)
            .map_err(|denial| self.failure(denial))
    }

    pub(crate) fn retry_admitted(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<WorthQueryProductBranchOwnerCleanupReceipt, WorthQueryProductBranchOwnerCleanupDenial>
    {
        let mut attempted = None;
        let outcome = execution.in_scope(|lease| {
            ExecutionWorkCeiling::new(execution.work_ceiling()).run_with_checkpoint(
                lease,
                None,
                |context| {
                    attempted = Some(self.runtime.owner_cleanup.retry_admitted(
                        execution,
                        self.identity,
                        &self.runtime,
                        retirements,
                        |units| {
                            context.checkpoint(units).map_err(|stop| {
                                WorthQueryProductBranchOwnerCleanupDenial::Execution(
                                    execution_denial::advancement_checkpoint_stop(stop),
                                )
                            })
                        },
                    ));
                },
            )
        });
        // Registry completion is an actual effect, not a prospective result that
        // a later original-request poll can turn into an unusable retry handle.
        if matches!(attempted, Some(Ok(_))) {
            return attempted.expect("captured completed cleanup");
        }
        match outcome {
            Ok(Ok(_)) => attempted.expect("completed scope ran cleanup"),
            Ok(Err(worth_execution::WorkCeilingDenial::Stopped(
                worth_execution::MapKernelStop::NestedStopped,
            )))
            | Err(worth_execution::WorkCeilingDenial::Stopped(
                worth_execution::MapKernelStop::NestedStopped,
            )) if attempted.is_some() => attempted.expect("actual classified refusal"),
            Ok(Err(denial)) | Err(denial) => {
                Err(WorthQueryProductBranchOwnerCleanupDenial::Execution(
                    execution_denial::advancement_scope_stop(denial),
                ))
            }
        }
    }

    fn failure(
        self,
        denial: WorthQueryProductBranchOwnerCleanupDenial,
    ) -> WorthQueryProductBranchOwnerCleanupFailure {
        WorthQueryProductBranchOwnerCleanupFailure {
            denial,
            cleanup: self,
        }
    }
}

mod court_doors_for_test;
