//! Product runtime entry points lending branded advancement custody.
use super::*;
use crate::advancement_phase::WorthQueryAdvancementPhase;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

impl crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime {
    /// Runs one host call inside the installed World's request policy.
    /// Custody follows the owner into descendant workers; unrelated calls own theirs.
    /// Zero memory is `PolicyMemoryLimit` at serial placement and a policy
    /// `MemoryLimit` at leased placement, before the callback begins.
    pub fn with_advancement<R>(
        &self,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        worth_execution::run_with_execution_stack(move || {
            self.with_advancement_on_execution_stack(body)
        })
    }

    #[inline(never)]
    fn with_advancement_on_execution_stack<R>(
        &self,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        self.open_host_advancement(worth_execution::CancellationToken::new(), None, false, body)
    }

    /// Runs a scoped host call under this installed World's policy and the
    /// caller's cancellation and deadline, lending only its branded phase.
    pub fn with_request_advancement<R>(
        &self,
        request: &WorthQueryRequestScope,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        worth_execution::run_with_execution_stack(move || {
            self.with_request_advancement_on_execution_stack(request, false, body)
        })
    }

    /// Runs a scoped call with explicit retention of the returned outcome.
    pub(crate) fn with_request_advancement_retaining<R>(
        &self,
        request: &WorthQueryRequestScope,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        worth_execution::run_with_execution_stack(move || {
            self.open_request_advancement(request, retain_returned_outcome, body)
        })
    }

    /// [`Self::with_request_advancement_retaining`] for one public read on the
    /// read stack tier. Its body only reads: effects belong on an owner entry.
    pub fn with_read_request_advancement<R>(
        &self,
        request: &WorthQueryRequestScope,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        worth_execution::run_with_read_execution_stack(move || {
            self.open_request_advancement(request, false, body)
        })
    }

    #[inline(never)]
    fn open_request_advancement<R>(
        &self,
        request: &WorthQueryRequestScope,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let _custody = OpeningCustody::enter()?;
        self.with_execution_placement(|placement| {
            let execution = QueryRequestExecution::open(placement, request);
            execution.run_product_advancement(self, retain_returned_outcome, body)
        })?
    }

    /// Runs a call funded by the caller's explicit allocation policy.
    pub(crate) fn with_funded_product_advancement<R>(
        &self,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
        cancellation: worth_execution::CancellationToken,
        deadline: Option<worth_execution::MonotonicDeadline>,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let _custody = OpeningCustody::enter()?;
        self.with_execution_placement(|placement| {
            let execution = match allocation_policy {
                worth_execution::ExecutionAllocationPolicy::SystemAllocation => {
                    QueryRequestExecution::open_control(placement, cancellation, deadline)
                }
                worth_execution::ExecutionAllocationPolicy::Execution(lease) => {
                    QueryRequestExecution::under_lease(lease, cancellation, deadline)
                }
            };
            execution.run_product_advancement(self, retain_returned_outcome, body)
        })?
    }

    /// Runs a call carrying the caller's exact original `ExecutionRequest`
    /// (both leased and lease-free `ExecutionRequest::serial`), preserving its
    /// work ceiling, memory limit, deadline, and cancellation end-to-end.
    pub(crate) fn with_execution_request_advancement<R>(
        &self,
        caller: worth_execution::ExecutionRequest<'_, '_>,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let _custody = OpeningCustody::enter()?;
        self.run_caller_request_advancement(
            caller,
            None,
            worth_execution::CancellationToken::new(),
            None,
            false,
            body,
        )
    }

    /// Runs a call carrying the caller's exact original `ExecutionRequest`,
    /// narrowed by BOTH the installed World placement and an explicit session
    /// policy + request scope (cancellation and deadline).
    pub(crate) fn with_application_execution_request<R>(
        &self,
        caller: worth_execution::ExecutionRequest<'_, '_>,
        policy: Option<worth_foundational::ExecutionRequestPolicy>,
        request: &WorthQueryRequestScope,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let _custody = OpeningCustody::enter()?;
        self.run_caller_request_advancement(
            caller,
            policy,
            request.cancellation().execution_token(),
            request.deadline(),
            retain_returned_outcome,
            body,
        )
    }

    /// Explicit bootstrap-to-Home advancement handoff for post-admission
    /// opening work (such as crash-recovered orphan branch retirement).
    /// Reuses the caller's active bootstrap opening custody on the current
    /// thread without spawning a worker thread, preserving the opening
    /// request's cancellation, deadline, work, and memory controls end-to-end.
    pub(crate) fn with_bootstrap_handed_off_advancement<R>(
        &self,
        bootstrap: &WorthQueryBootstrapAdvancementPhase<'_>,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let caller = bootstrap.execution_request();
        caller.consult().map_err(advancement_denial)?;
        self.run_caller_request_advancement(
            caller,
            None,
            worth_execution::CancellationToken::new(),
            None,
            retain_returned_outcome,
            body,
        )
    }

    fn run_caller_request_advancement<R>(
        &self,
        caller: worth_execution::ExecutionRequest<'_, '_>,
        ceiling_policy: Option<worth_foundational::ExecutionRequestPolicy>,
        scope_cancellation: worth_execution::CancellationToken,
        scope_deadline: Option<worth_execution::MonotonicDeadline>,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        self.with_execution_placement(|placement| {
            let execution = match caller.allocation_policy() {
                worth_execution::ExecutionAllocationPolicy::Execution(lease) => {
                    QueryRequestExecution::under_lease_within_placement(
                        lease,
                        placement,
                        ceiling_policy,
                        scope_cancellation,
                        caller.deadline(),
                        scope_deadline,
                    )
                }
                worth_execution::ExecutionAllocationPolicy::SystemAllocation => {
                    QueryRequestExecution::open_serial_request(
                        placement,
                        caller,
                        ceiling_policy,
                        scope_cancellation,
                        scope_deadline,
                    )
                }
            };
            execution.run_product_advancement(self, retain_returned_outcome, body)
        })?
    }

    #[inline(never)]
    fn with_request_advancement_on_execution_stack<R>(
        &self,
        request: &WorthQueryRequestScope,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        self.open_host_advancement(
            request.cancellation().execution_token(),
            request.deadline(),
            retain_returned_outcome,
            body,
        )
    }

    fn open_host_advancement<R>(
        &self,
        cancellation: worth_execution::CancellationToken,
        deadline: Option<worth_execution::MonotonicDeadline>,
        retain_returned_outcome: bool,
        body: impl for<'scope> FnOnce(WorthQueryAdvancementPhase<'scope>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let _custody = OpeningCustody::enter()?;
        self.with_execution_placement(|placement| {
            QueryRequestExecution::open_control(placement, cancellation, deadline)
                .run_product_advancement(self, retain_returned_outcome, body)
        })?
    }
}
