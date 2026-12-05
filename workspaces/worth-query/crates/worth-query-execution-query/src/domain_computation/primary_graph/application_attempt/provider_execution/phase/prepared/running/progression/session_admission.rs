use worth_query_execution_runtime::facade::provider_session::WorthQueryProviderProductObservation;
use worth_query_execution_runtime::facade::ports::RunningDirectRunInternalPort as _;
use crate::domain_computation::primary_graph::application_attempt::provider_execution::outcome::WorthQueryProviderProgressionOutcome;
use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::running::progression::registered::RegisteredProviderAttemptRuntimeExt as _;
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as DenialStage;

pub struct WorthQueryAdmittedProviderSession<'run> {
    staged: crate::domain_computation::WorthQuerySessionBoundReadsAndEffects<'run>,
    mutation_run:
        crate::domain_computation::provider_session::WorthQueryProviderSessionBoundMutationRun,
}

pub struct WorthQueryProviderSessionAdmissionFailure {
    outcome: WorthQueryProviderProgressionOutcome,
    mutation_run: crate::domain_computation::provider_session::WorthQueryMutationRunBinding,
}

pub struct WorthQueryRegisteredProviderSession<'run> {
    registered: super::WorthQueryRegisteredProviderAttempt<'run>,
    mutation_run:
        crate::domain_computation::provider_session::WorthQueryProviderSessionBoundMutationRun,
}

pub struct WorthQueryProviderSessionRegistrationFailure {
    outcome: WorthQueryProviderProgressionOutcome,
    mutation_run:
        crate::domain_computation::provider_session::WorthQueryProviderSessionBoundMutationRun,
}

pub fn admit_provider_session<'run>(
    phase: &'run worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    running: &'run mut crate::domain_computation::WorthQueryRunningDirectRun,
    graph: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
    product: crate::basis::WorthQueryProductBranchLease,
    mutation_run: crate::domain_computation::provider_session::WorthQueryMutationRunBinding,
) -> Result<WorthQueryAdmittedProviderSession<'run>, WorthQueryProviderSessionAdmissionFailure> {
    admit_provider_plan(
        phase,
        running.admit_provider_execution_plan(graph),
        product,
        mutation_run,
    )
}

/// Borrowed ordinary runs and owned coupled runs enter the same protocol owner.
pub fn admit_provider_plan<'run>(
    phase: &'run worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    plan: Result<
        crate::domain_computation::provider_session::WorthQueryAdmittedProviderExecutionPlan<'run>,
        crate::domain_computation::WorthQueryProviderSessionFailure,
    >,
    product: crate::basis::WorthQueryProductBranchLease,
    mutation_run: crate::domain_computation::provider_session::WorthQueryMutationRunBinding,
) -> Result<WorthQueryAdmittedProviderSession<'run>, WorthQueryProviderSessionAdmissionFailure> {
    let staged = match plan
        .and_then(|plan| {
            let observation: WorthQueryProviderProductObservation =
                product.into_provider_product_observation();
            plan.bind_application_product(observation)
        })
        .and_then(|plan| plan.admit_session(phase))
        .and_then(|(grant, receiver)| grant.prepare(receiver, phase))
        .map(|prepared| prepared.bind_reads_and_effects())
    {
        Ok(staged) => staged,
        Err(cause) => {
            return Err(WorthQueryProviderSessionAdmissionFailure {
                outcome: WorthQueryProviderProgressionOutcome::Denied(
                    crate::domain_computation::primary_graph::application_attempt::provider_compare_denial::provider_session_admission_denied(cause)),
                mutation_run,
            })
        }
    };
    let terminal_binding = staged.provider_session_terminal_binding();
    match mutation_run.bind_provider_session(terminal_binding) {
        Ok(bound) => Ok(WorthQueryAdmittedProviderSession {
            staged,
            mutation_run: bound,
        }),
        Err(mutation_run) => {
            let _ = staged.abort();
            Err(WorthQueryProviderSessionAdmissionFailure {
                outcome: WorthQueryProviderProgressionOutcome::Denied(
                    crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitDenial::provider_rejected_with_detail(
                        DenialStage::ProviderPlan, "provider session does not match the admitted mutation run")),
                mutation_run,
            })
        }
    }
}

pub fn admit_coupled_provider_session<'run>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &'run worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    running: crate::domain_computation::WorthQueryRunningDirectRun,
    graph: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
    product: crate::basis::WorthQueryProductBranchLease,
    mutation_run: crate::domain_computation::provider_session::WorthQueryMutationRunBinding,
) -> CoupledProviderSessionAdmission<'run> {
    use crate::domain_computation::provider_session::CoupledProviderPlanAdmission as Plan;
    match running.into_coupled_provider_execution_plan(execution, graph) {
        Plan::Admitted { plan, returned } => CoupledProviderSessionAdmission::Entered {
            session: admit_provider_plan(phase, Ok(plan), product, mutation_run),
            returned,
        },
        Plan::Refused { cause, returned } => CoupledProviderSessionAdmission::Entered {
            session: admit_provider_plan(phase, Err(cause), product, mutation_run),
            returned,
        },
        Plan::AllocationDenied { run, cause } => {
            CoupledProviderSessionAdmission::AllocationDenied {
                run,
                cause,
                mutation_run,
            }
        }
    }
}
pub enum CoupledProviderSessionAdmission<'run> {
    Entered {
        session: Result<
            WorthQueryAdmittedProviderSession<'run>,
            WorthQueryProviderSessionAdmissionFailure,
        >,
        returned: crate::domain_computation::provider_session::ReturnedProviderDirectRun,
    },
    AllocationDenied {
        run: crate::domain_computation::WorthQueryRunningDirectRun,
        cause: worth_execution::ExecutionAllocationDenial,
        mutation_run: crate::domain_computation::provider_session::WorthQueryMutationRunBinding,
    },
}

impl<'run> WorthQueryAdmittedProviderSession<'run> {
    #[allow(dead_code)]
    pub fn terminal_binding(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding {
        self.staged.provider_session_terminal_binding()
    }

    pub fn register<Schema, Operation, Input, Scope>(
        self,
        authorization: &mut crate::domain_computation::authorization::WorthQueryProviderCommitAuthorization,
        prepared: super::WorthQueryPreparedApplicationProviderAttempt,
        attempt_basis: super::WorthQueryApplicationAttemptBasis,
        context: super::WorthQueryProviderAttemptRegistrationContext<
            '_,
            Schema,
            Operation,
            Input,
            Scope,
        >,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<
        WorthQueryRegisteredProviderSession<'run>,
        WorthQueryProviderSessionRegistrationFailure,
    > {
        match authorization.register_provider_attempt(
            prepared,
            self.staged,
            attempt_basis,
            context,
            allocation_policy,
        ) {
            Ok(registered) => Ok(WorthQueryRegisteredProviderSession {
                registered,
                mutation_run: self.mutation_run,
            }),
            Err(outcome) => Err(WorthQueryProviderSessionRegistrationFailure {
                outcome,
                mutation_run: self.mutation_run,
            }),
        }
    }
}

impl WorthQueryProviderSessionAdmissionFailure {
    pub fn into_completion(self) -> super::WorthQueryProviderProgressionCompletion {
        super::WorthQueryProviderProgressionCompletion {
            outcome: self.outcome,
            cleanup: super::WorthQueryApplicationMutationCleanupOwner::Unbound(self.mutation_run),
        }
    }
}

impl WorthQueryProviderSessionRegistrationFailure {
    pub fn into_completion(self) -> super::WorthQueryProviderProgressionCompletion {
        super::WorthQueryProviderProgressionCompletion {
            outcome: self.outcome,
            cleanup: super::WorthQueryApplicationMutationCleanupOwner::ProviderBound(
                self.mutation_run,
            ),
        }
    }
}

impl<'run> WorthQueryRegisteredProviderSession<'run> {
    pub fn into_coupled_parts(
        self,
    ) -> (
        super::WorthQueryRegisteredProviderAttempt<'run>,
        crate::domain_computation::provider_session::WorthQueryProviderSessionBoundMutationRun,
    ) {
        (self.registered, self.mutation_run)
    }

    pub fn deny(
        self,
        outcome: WorthQueryProviderProgressionOutcome,
    ) -> super::WorthQueryProviderProgressionCompletion {
        super::WorthQueryProviderProgressionCompletion {
            outcome,
            cleanup: super::WorthQueryApplicationMutationCleanupOwner::ProviderBound(
                self.mutation_run,
            ),
        }
    }

    pub fn progress<Schema, Operation, Input, Scope>(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &'run worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        authority: &super::WorthQueryApplicationCommitProgressionAuthority<
            '_,
            '_,
            Schema,
            Operation,
            Input,
            Scope,
        >,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> super::WorthQueryProviderProgressionCompletion
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
        Input: Clone + Send + Sync + 'static,
    {
        super::WorthQueryProviderProgressionCompletion {
            outcome: self
                .registered
                .progress(execution, phase, authority, allocation_policy),
            cleanup: super::WorthQueryApplicationMutationCleanupOwner::ProviderBound(
                self.mutation_run,
            ),
        }
    }
}

mod court_doors_for_test {
    use super::*;

    impl<'run> WorthQueryAdmittedProviderSession<'run> {
        #[doc(hidden)]
        pub fn staged_for_test(
            &self,
        ) -> &crate::domain_computation::WorthQuerySessionBoundReadsAndEffects<'run> {
            &self.staged
        }
    }

    impl<'run> WorthQueryAdmittedProviderSession<'run> {
        #[doc(hidden)]
        pub fn register_for_test<Schema, Operation, Input, Scope>(
            self,
            authorization: &mut crate::domain_computation::authorization::WorthQueryProviderCommitAuthorization,
            prepared: super::super::WorthQueryPreparedApplicationProviderAttempt,
            attempt_basis: super::super::WorthQueryApplicationAttemptBasis,
            context: super::super::WorthQueryProviderAttemptRegistrationContext<
                '_,
                Schema,
                Operation,
                Input,
                Scope,
            >,
            allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
        ) -> Result<
            WorthQueryRegisteredProviderSession<'run>,
            WorthQueryProviderSessionRegistrationFailure,
        > {
            Self::register::<Schema, Operation, Input, Scope>(
                self,
                authorization,
                prepared,
                attempt_basis,
                context,
                allocation_policy,
            )
        }
    }

    impl<'run> WorthQueryRegisteredProviderSession<'run> {}

    impl WorthQueryProviderSessionRegistrationFailure {
        #[doc(hidden)]
        pub fn into_completion_for_test(
            self,
        ) -> super::super::WorthQueryProviderProgressionCompletion {
            Self::into_completion(self)
        }
    }

    impl<'run> WorthQueryRegisteredProviderSession<'run> {
        #[doc(hidden)]
        pub fn progress_for_test<Schema, Operation, Input, Scope>(
            self,
            execution: &worth_execution::ExecutionRequest<'_, '_>,
            phase: &'run worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            authority: &super::super::WorthQueryApplicationCommitProgressionAuthority<
                '_,
                '_,
                Schema,
                Operation,
                Input,
                Scope,
            >,
            allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
        ) -> super::super::WorthQueryProviderProgressionCompletion
        where
            Schema: worth_query_installation::facade::ApplicationSchema,
            Input: Clone + Send + Sync + 'static,
        {
            Self::progress::<Schema, Operation, Input, Scope>(
                self,
                execution,
                phase,
                authority,
                allocation_policy,
            )
        }
    }

    impl<'run> WorthQueryRegisteredProviderSession<'run> {
        #[doc(hidden)]
        pub fn registered_into_for_test(
            self,
        ) -> super::super::WorthQueryRegisteredProviderAttempt<'run> {
            self.registered
        }
    }

    impl<'run> WorthQueryRegisteredProviderSession<'run> {
        #[doc(hidden)]
        pub fn into_parts_for_test(
            self,
        ) -> (
            super::super::WorthQueryRegisteredProviderAttempt<'run>,
            crate::domain_computation::provider_session::WorthQueryProviderSessionBoundMutationRun,
        ) {
            (self.registered, self.mutation_run)
        }
    }
}
