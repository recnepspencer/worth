//! A completed real operation read cannot commit past a competing source publication.
use worth_query_execution::facade::primary_graph::CommitPlan;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::*;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::OptionalSchema as Schema;
use std::time::Duration;
#[test]
fn absent_aspect_read_stales_when_other_field_materializes_before_commit() {
    let runtime = crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::install::<Schema>(false);
    let request = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope();
    let external = worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::authentication::authenticate_external(
        runtime.installed_schema(),
        "alice",
        Duration::from_secs(60),
        &request,
    );
    runtime
        .with_application_advancement(&request, |phase| {
            let selected = runtime
                .on_branch(runtime.current_world())
                .select(&phase)
                .unwrap();
            let principal_binding = runtime
                .installed_schema()
                .principal_binding(ConsumerPrincipalBinding::reference())
                .unwrap();
            let principal = selected
                .resolve_authenticated_principal(
                    &phase,
                    &principal_binding,
                    &external,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let source = selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
                    crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::ANCHOR.to_owned(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let operation = runtime
                .installed_schema()
                .installed_operation(Produce::reference())
                .unwrap();
            let admitted = selected
                .authorize_operation(
                    &phase,
                    &principal,
                    &source,
                    &operation,
                    Default::default(),
                    &request,
                )
                .unwrap();
            let (_, snapshot, _) = (*runtime
                .mutation_projection_for_test())
                .project_admitted_operation(
                    &phase,
                    &admitted,
                    |reader, root| {
                        assert_eq!(
                            reader
                                .decision_field(root, select_field::<_, _, _, <SourceSelection as RecordSelection>::Value, _, _>(TopologyRecords, Body, SourceNotes, "SourceSelection"))
                                .unwrap(),
                            None
                        );
                        let called = std::cell::Cell::new(false);
                        assert_eq!(
                            reader
                                .decision_field_with_predecode_admission_for_test(
                                    root,
                                    select_field::<_, _, _, <SourceSelection as RecordSelection>::Value, _, _>(TopologyRecords, Body, SourceNotes, "SourceSelection"),
                                    |_, _| {
                                        called.set(true);
                                        Ok::<_, ()>(())
                                    },
                                    &|| Ok(())
                                )
                                .unwrap()
                                .unwrap(),
                            None
                        );
                        assert!(!called.get());
                    },
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .into_parts();
            let reads = runtime
                .begin_projected_application_read_attempt(
                    &phase,
                    admitted,
                    snapshot,
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
                .complete_projected_dependencies(
                    &phase,
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap();
            let program = reads.begin_effect_program().finish().unwrap();
            // Close the read before entering the distinct actual native publication.
            // The original read/program and its pin remain retained for comparison.
            crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::journey::materialize_source_in_phase(&runtime, &phase);
            let input = Input {
                scope_key: crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::ANCHOR.to_owned(),
                incomplete: false,
            };
            let key = 800_u64;
            let identities =
                ApplicationMutationIdentities::<Schema, Binding<Schema, false>>::encode(
                    &key, &input,
                )
                .unwrap();
            let execution = phase
                .checked_execution_request_for((*runtime.runtime_for_test()).product_runtime_for_test())
                .unwrap();
            // This is the real installed conditional-program entry, which checks the
            // current occurrence/program and registered operation before fact comparison.
            let outcome = runtime.compare_and_commit(
program,
CommitPlan::ordinary(WorthQueryApplicationIdempotencyBinding::for_mutation_identities(&identities)).within_request(&phase, &execution).for_output_producer(Some((
                    runtime.installed_program().identity(),
                    runtime.installed_program().revision(),
                ))).retain_output_observation(),
worth_execution::ExecutionAllocationPolicy::SystemAllocation,
);
            let WorthQueryApplicationCommitOutcome::Stale(stale) = outcome else {
                panic!("changed absence must stale before effects: {outcome:?}")
            };
            assert!(stale.stale_fact_count() > 0);
        })
        .unwrap();
}
