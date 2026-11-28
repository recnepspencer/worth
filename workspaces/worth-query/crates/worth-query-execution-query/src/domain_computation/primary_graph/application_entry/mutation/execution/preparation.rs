//! Owner-only mutation preparation; all lent read capability ends here.
use super::super::DecisionReader;
use super::*;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::ProjectedReadSetInternalPort as _;
use worth_query_execution_lineage::facade::ports::ApplicationInvariantProjectionExecutionInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_mutation_handler_plan<'advance: 'authority, 'authority, Binding>(
        &self,
        phase: &'advance WorthQueryAdvancementPhase<'advance>,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        principal_identity: &Binding::PrincipalIdentity,
        admission: WorthQueryAdmittedApplicationOperation<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        on_contact: impl FnOnce(),
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, 'authority>,
    ) -> Result<
        PreparedMutationHandler<'advance, 'authority, Schema, Binding>,
        WorthQueryMutationHandlerExecutionReport<std::convert::Infallible, Binding::Denial>,
    >
    where
        Binding: ApplicationMutationBinding<Schema>,
    {
        self.prepare_mutation_handler_plan_with_source_access::<Binding>(
            phase,
            identities,
            principal_identity,
            None,
            admission,
            on_contact,
            allocation_policy,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_mutation_handler_plan_with_source_access<
        'advance: 'authority,
        'authority,
        Binding,
    >(
        &self,
        phase: &'advance WorthQueryAdvancementPhase<'advance>,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        principal_identity: &Binding::PrincipalIdentity,
        source_query: Option<
            &crate::domain_computation::primary_graph::application_query::SourceQueryReaderAccess<
                '_,
                Schema,
            >,
        >,
        admission: WorthQueryAdmittedApplicationOperation<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        on_contact: impl FnOnce(),
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, 'authority>,
    ) -> Result<
        PreparedMutationHandler<'advance, 'authority, Schema, Binding>,
        WorthQueryMutationHandlerExecutionReport<std::convert::Infallible, Binding::Denial>,
    >
    where
        Binding: ApplicationMutationBinding<Schema>,
    {
        self.prepare_mutation_handler_plan_on_basis::<Binding>(
            phase,
            identities,
            principal_identity,
            source_query,
            admission,
            None,
            None,
            None,
            on_contact,
            allocation_policy,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_mutation_handler_plan_on_basis<'advance: 'authority, 'authority, Binding>(
        &self,
        phase: &'advance WorthQueryAdvancementPhase<'advance>,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        principal_identity: &Binding::PrincipalIdentity,
        source_query: Option<
            &crate::domain_computation::primary_graph::application_query::SourceQueryReaderAccess<
                '_,
                Schema,
            >,
        >,
        admission: WorthQueryAdmittedApplicationOperation<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        applied: Option<(
            &worth_relational::facade::runtime::RelationalPinnedRead,
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        )>,
        own_outputs: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
        prepared_inputs: Option<PreparedMutationInputs<Schema, Binding>>,
        on_contact: impl FnOnce(),
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, 'authority>,
    ) -> Result<
        PreparedMutationHandler<'advance, 'authority, Schema, Binding>,
        WorthQueryMutationHandlerExecutionReport<std::convert::Infallible, Binding::Denial>,
    >
    where
        Binding: ApplicationMutationBinding<Schema>,
    {
        if prepared_inputs.is_some() && applied.is_none() {
            return Err(WorthQueryMutationHandlerExecutionReport::new(
                Err(MutationHandlerExecutionDenial::InputNotAdmitted),
                WorthQueryMutationHandlerWork::NotStarted,
            ));
        }
        let execution = match phase.execution_for(&self.runtime.product_runtime) {
            Ok(execution) => execution,
            Err(cause) => {
                return Err(WorthQueryMutationHandlerExecutionReport::new(
                    Err(MutationHandlerExecutionDenial::ForeignAdvancementPhase(
                        cause,
                    )),
                    WorthQueryMutationHandlerWork::NotStarted,
                ))
            }
        };
        if let Err(denial) = admission.validate_mutation_entry(
            self.runtime.authority_identity(),
            &self.installed_schema.binding_identity(),
            &self.runtime.installed_operations,
        ) {
            return Err(WorthQueryMutationHandlerExecutionReport::new(
                Err(denial),
                WorthQueryMutationHandlerWork::NotStarted,
            ));
        }
        if admission
            .governed_input_identity()
            .is_some_and(|admitted| admitted != identities.input_identity())
        {
            return Err(WorthQueryMutationHandlerExecutionReport::new(
                Err(MutationHandlerExecutionDenial::InputNotAdmitted),
                WorthQueryMutationHandlerWork::NotStarted,
            ));
        }
        if let Err(denial) = self.admit_directory_mutation::<Binding>() {
            return Err(WorthQueryMutationHandlerExecutionReport::new(
                Err(denial),
                WorthQueryMutationHandlerWork::NotStarted,
            ));
        }
        let handler = match self.mutation_handler_for_attempt::<Binding>() {
            Ok(installed) => installed,
            Err(denial) => {
                return Err(WorthQueryMutationHandlerExecutionReport::new(
                    Err(denial),
                    WorthQueryMutationHandlerWork::NotStarted,
                ))
            }
        };
        // The handler is found but never called unless the brand was minted
        // for this installed binding's operation and input types.
        if let Err(denial) = admission.validate_installed_mutation_binding(
            self.installed_schema
                .installed_mutation_binding_descriptor(Binding::IDENTITY),
        ) {
            return Err(WorthQueryMutationHandlerExecutionReport::new(
                Err(denial),
                WorthQueryMutationHandlerWork::NotStarted,
            ));
        }

        let input = identities.mutation_input();
        let request = admission.publication_request();
        let allocation_control = crate::domain_computation::primary_graph::request_allocation_control::RequestAllocationControl::new(
            request,
            allocation_policy,
        );
        let operation_scope_binding = admission.operation_scope_binding().clone();
        let context_use = std::cell::Cell::new(prepared_inputs.as_ref().map_or_else(
            crate::domain_computation::primary_graph::handler::DecisionContextUse::default,
            PreparedMutationInputs::context_use,
        ));
        let interruption = std::cell::Cell::new(None);
        let mut admission = admission;
        let admitted_at = phase.settle_admitted_at(|| admission.admitted_at());
        admission.inherit_admitted_at(admitted_at);
        let mut handler_contacted = false;
        let phase_request = match phase.execution_request_for(&self.runtime.product_runtime) {
            Ok(request) => request,
            Err(cause) => {
                return Err(WorthQueryMutationHandlerExecutionReport::new(
                    Err(MutationHandlerExecutionDenial::ForeignAdvancementPhase(
                        cause,
                    )),
                    WorthQueryMutationHandlerWork::NotStarted,
                ))
            }
        };
        if let Err(denial) = self.validate_projected_source_facts(&phase_request, &admission) {
            return Err(WorthQueryMutationHandlerExecutionReport::new(
                Err(MutationHandlerExecutionDenial::Attempt(denial)),
                WorthQueryMutationHandlerWork::NotStarted,
            ));
        }
        let mut captured_retention = None;
        let projection = |reader: &mut crate::domain_computation::primary_graph::WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Binding::Operation>, scope: &crate::domain_computation::primary_graph::WorthQueryInvariantEntityIdentity<Schema, <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope>| {
                        let decision_reader = DecisionReader::<Schema, Binding>::new(
                            reader,
                            scope,
                            principal_identity,
                            &operation_scope_binding,
                            identities,
                            execution,
                            &context_use,
                            &interruption,
                            crate::domain_computation::primary_graph::handler::ConditionalDefinitionAdmission::new(
                                self, admission.graph_work().mutation_product(),
                            ),
                            admitted_at,
                            source_query,
                        );
                        on_contact();
                        handler_contacted = true;
                        match prepared_inputs {
                            Some(captured) => {
                                let (plan, retained) = captured.prepare(handler.as_ref(), input, decision_reader);
                                captured_retention = Some(retained);
                                plan
                            }
                            None => handler.prepare_decision_owned(input, decision_reader),
                        }
                    };
        let source_query_port = source_query.map(|access| {
            access as &dyn worth_query_execution_lineage::facade::ports::SourceQueryReaderPort
        });
        let projected = match applied {
            None => self
                .mutation_projection
                .project_admitted_operation_with_source_access(
                    &phase_request,
                    &admission,
                    projection,
                    allocation_control.policy(),
                    source_query_port,
                    Some(&context_use),
                )
                .map(|projected| {
                    let (plan, projection, work) = projected.into_parts();
                    (
                        plan,
                        super::projection::PreparedMutationProjection::Committed(projection),
                        work,
                    )
                }),
            Some((before, candidate)) => self
                .mutation_projection
                .project_applied_operation(
                    &phase_request,
                    &admission,
                    before,
                    candidate,
                    own_outputs,
                    source_query_port,
                    source_query_port.map(|_| &context_use),
                    projection,
                    allocation_control.policy(),
                )
                .map(|(plan, decision, work)| {
                    (
                        plan,
                        super::projection::PreparedMutationProjection::Applied {
                            decision,
                            pin: candidate.clone(),
                            own_outputs: own_outputs.cloned(),
                        },
                        work,
                    )
                }),
        };
        let projected = match projected {
            Ok(projected) => projected,
            Err(denial) => {
                let work = denial
                    .projection_work()
                    .map_or(WorthQueryMutationHandlerWork::NotStarted, |work| {
                        WorthQueryMutationHandlerWork::captured(work, handler_contacted)
                    });
                return Err(WorthQueryMutationHandlerExecutionReport::new(
                    Err(MutationHandlerExecutionDenial::Projection(denial)),
                    work,
                ));
            }
        };
        let (plan, projection, work) = projected;
        // A decision can swallow its poll result, but cannot turn an observed
        // interruption into prepared compute, a candidate, or reusable input.
        if let Some(interruption) = interruption.get() {
            return Err(WorthQueryMutationHandlerExecutionReport::new(
                Ok(match interruption {
                    super::super::HandlerInterruption::Cancelled => HandlerResult::Cancelled,
                    super::super::HandlerInterruption::DeadlineExceeded => {
                        HandlerResult::DeadlineExceeded
                    }
                }),
                WorthQueryMutationHandlerWork::captured(work, handler_contacted),
            ));
        }
        let context_use = if plan.has_compute() {
            context_use.get().managed_computation()
        } else {
            context_use.get()
        };
        Ok(PreparedMutationHandler::new(
            plan,
            execution,
            projection,
            move |runtime, identities, decision, projection| {
                let mut outcome = (|| {
                    let decision = match decision {
                        HandlerResult::Completed(decision) => decision,
                        HandlerResult::DomainDenied(denial) => {
                            return Ok(HandlerResult::DomainDenied(denial));
                        }
                        HandlerResult::ExecutionDenied(denial) => {
                            return Err(MutationHandlerExecutionDenial::Handler(denial));
                        }
                        HandlerResult::Cancelled => return Ok(HandlerResult::Cancelled),
                        HandlerResult::DeadlineExceeded => {
                            return Ok(HandlerResult::DeadlineExceeded)
                        }
                    };
                    let mut admission = admission;
                    admission.record_decision_context_use(context_use);
                    let mut reads = projection
                        .begin_read_attempt(
                            runtime,
                            &phase_request,
                            admission,
                            allocation_control.policy(),
                        )
                        .map_err(MutationHandlerExecutionDenial::Attempt)?
                        .complete_projected_dependencies_with_request(
                            &phase_request,
                            allocation_control.policy(),
                        )
                        .map_err(MutationHandlerExecutionDenial::Attempt)?;
                    let _captured_memory = captured_retention
                        .map(|retained| {
                            retained.complete(
                                &mut reads,
                                runtime,
                                &phase_request,
                                allocation_control.policy(),
                            )
                        })
                        .transpose()
                        .map_err(MutationHandlerExecutionDenial::Attempt)?;
                    super::build_handler_candidate(
                        reads,
                        handler.as_ref(),
                        identities,
                        decision,
                        &phase_request,
                        Some(&|| runtime.issue_application_mutation_partition()),
                        runtime.installed_schema().value_bindings(),
                    )
                })();
                if let Ok(HandlerResult::Completed(completed)) = &mut outcome {
                    completed.record_planning_context(context_use);
                }
                WorthQueryMutationHandlerExecutionReport::new(
                    outcome,
                    WorthQueryMutationHandlerWork::captured(work, handler_contacted),
                )
            },
        ))
    }
}
