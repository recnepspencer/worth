use crate::process::domain_computation::managed_run::tests::*;

pub struct VariableWidthProvider;

pub struct VariableWidthExecution;

pub struct CumulativeOutputProvider {
    pub advances: Arc<AtomicUsize>,
}

pub struct CumulativeOutputExecution {
    pub advances: Arc<AtomicUsize>,
}

impl WorthQueryGraphProviderExecution for VariableWidthExecution {
    fn advance(
        &mut self,
        step: &mut WorthQueryGraphProviderStep,
    ) -> Result<WorthQueryGraphProviderStepDisposition, WorthQueryGraphProviderFailure> {
        step.perform_work_unit(|| Ok(()))?;
        step.emit_projection_chunk(variable_width_material(8_192))
            .map_err(step_failure)?;
        WorthQueryGraphProviderStepDisposition::complete("variable-width")
            .map_err(WorthQueryGraphProviderFailure::new)
    }

    fn dispose(&mut self) -> Result<(), WorthQueryGraphProviderFailure> {
        Ok(())
    }
}

impl WorthQueryGraphParticipationProvider<ManagedGraph> for VariableWidthProvider {
    type Execution = VariableWidthExecution;

    fn execution_resource_support(
        &self,
    ) -> worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport {
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::provider_session::tests::execution_resource_support("variable-width", 8)
    }

    fn begin(
        &self,
        _call: &WorthQueryGraphProviderCall,
        start: &mut WorthQueryGraphProviderExecutionStart,
    ) -> Result<
        WorthQueryCooperativeGraphProviderExecution<Self::Execution>,
        WorthQueryGraphProviderFailure,
    > {
        admit_provider_execution(start, VariableWidthExecution)
    }
}

impl WorthQueryGraphProviderExecution for CumulativeOutputExecution {
    fn advance(
        &mut self,
        step: &mut WorthQueryGraphProviderStep,
    ) -> Result<WorthQueryGraphProviderStepDisposition, WorthQueryGraphProviderFailure> {
        self.advances.fetch_add(1, Ordering::Relaxed);
        step.perform_work_unit(|| Ok(()))?;
        step.emit_projection_chunk(variable_width_material(1_536))
            .map_err(step_failure)?;
        Ok(WorthQueryGraphProviderStepDisposition::continue_work())
    }

    fn dispose(&mut self) -> Result<(), WorthQueryGraphProviderFailure> {
        Ok(())
    }
}

impl WorthQueryGraphParticipationProvider<ManagedGraph> for CumulativeOutputProvider {
    type Execution = CumulativeOutputExecution;

    fn execution_resource_support(
        &self,
    ) -> worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport {
        worth_query_testkit_execution_primary_graph_application_attempt_2::domain_computation::provider_session::tests::execution_resource_support(
            "cumulative-output",
            8,
        )
    }

    fn begin(
        &self,
        _call: &WorthQueryGraphProviderCall,
        start: &mut WorthQueryGraphProviderExecutionStart,
    ) -> Result<
        WorthQueryCooperativeGraphProviderExecution<Self::Execution>,
        WorthQueryGraphProviderFailure,
    > {
        admit_provider_execution(
            start,
            CumulativeOutputExecution {
                advances: Arc::clone(&self.advances),
            },
        )
    }
}

#[test]
fn one_variable_width_row_cannot_escape_the_retained_memory_ceiling() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let (running, graph) = managed_graph_run_with_provider(
            WorthQueryOperationGraphAccess::Project,
            VariableWidthProvider,
            resource_request,
        );
        let installed_running_phase = execution.phase_for_direct_for_test(&running);

        let active = running
            .begin_graph_execution(
                &installed_running_phase,
                &graph,
                WorthQueryManagedGraphCallRequest::new(
                    WorthQueryGraphProviderCallKind::Project,
                    "variable-width",
                ),
            )
            .expect("variable-width provider should reach its governed step");
        let terminal = match active.advance(&installed_running_phase) {
            WorthQueryDirectGraphStepOutcome::Failed(terminal) => terminal,
            _ => panic!("variable-width row escaped the retained-memory ceiling"),
        };
        assert_eq!(terminal.provider_work().completed_work_units(), 1);
        assert_eq!(terminal.provider_work().retained_bytes(), 0);
        assert!(terminal.provider_work().peak_retained_bytes() > 4_096);
        assert_eq!(terminal.provider_work().queue_state_mutation_count(), 0);
        terminal
            .cleanup()
            .expect("over-budget projection must preserve cleanup authority");
    });
}

#[test]
fn acknowledged_chunks_remain_cumulatively_bounded_until_receipt_seal() {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let bootstrap = active_phase.bootstrap_for_test();
        let resource_request = bootstrap.execution_request();

        let phase = &active_phase;
        let execution = phase;

        let advances = Arc::new(AtomicUsize::new(0));
        let (running, graph) = managed_graph_run_with_provider(
            WorthQueryOperationGraphAccess::Project,
            CumulativeOutputProvider {
                advances: Arc::clone(&advances),
            },
            resource_request,
        );
        let installed_running_phase = execution.phase_for_direct_for_test(&running);

        let mut outcome = running
            .begin_graph_execution(
                &installed_running_phase,
                &graph,
                WorthQueryManagedGraphCallRequest::new(
                    WorthQueryGraphProviderCallKind::Project,
                    "cumulative-output",
                ),
            )
            .expect("the bounded stream should start")
            .advance(&installed_running_phase);
        let terminal = loop {
            outcome = match outcome {
                WorthQueryDirectGraphStepOutcome::ChunkReady(chunk) => chunk.acknowledge(),
                WorthQueryDirectGraphStepOutcome::Continue(active) => {
                    active.advance(&installed_running_phase)
                }
                WorthQueryDirectGraphStepOutcome::Failed(terminal) => break terminal,
                _ => panic!("cumulative output did not reach the retained-byte boundary"),
            };
        };

        assert!(advances.load(Ordering::Relaxed) > 1);
        assert_eq!(terminal.provider_work().output_retained_bytes(), 0);
        assert_eq!(terminal.provider_work().retained_bytes(), 0);
        assert!(terminal.provider_work().peak_retained_bytes() > 1_536);
        terminal
            .cleanup()
            .expect("cumulative output denial must release every retained chunk");
    });
}

pub fn variable_width_material(capacity: usize) -> WorthQueryGraphReadMaterial {
    let mut value = String::with_capacity(capacity);
    value.push('x');
    let path = CanonicalFieldPath::single(FieldKey::new("value").unwrap());
    WorthQueryGraphReadMaterial::new([WorthQueryGraphReadRow::from_native_fields(
        "variable-width-entity",
        [(path, AspectValue::String(InternedString::from(value)))]
            .into_iter()
            .collect(),
    )
    .unwrap()])
}

pub fn step_failure(
    denial: worth_query_execution::facade::domain_computation::WorthQueryGraphProviderStepDenial,
) -> WorthQueryGraphProviderFailure {
    WorthQueryGraphProviderFailure::new(denial.detail())
}
