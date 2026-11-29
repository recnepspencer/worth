//! A real installed Program action, without any producer association.
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::*;
use std::num::NonZeroUsize;
use std::time::Duration;
use worth_query_decl::facade::application_query::ApplicationQueryParameterSet;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::application_installation::WorthQueryProgramOwner;

pub fn commit<Schema: BirthSchema>(
    runtime: &crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::Application<Schema>,
    key: &str,
) -> WorthQueryApplicationCommitReceipt {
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
            let root = selected
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    key.to_owned(),
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let operation = runtime
                .installed_schema()
                .installed_operation(OrdinaryProduce::reference())
                .unwrap();
            let mut admission = selected
                .authorize_operation(
                    &phase,
                    &principal,
                    &root,
                    &operation,
                    Default::default(),
                    &request,
                )
                .unwrap();
            let query = runtime
                .installed_schema()
                .installed_query_binding::<PlanarReadBinding<Schema>>()
                .unwrap();
            let access = WorthQueryApplicationQueryAccessContext::new(&principal, &root);
            let plan = selected
                .admit_application_query(
                    &phase,
                    query.query(),
                    &access,
                    ApplicationQueryParameterSet::new(),
                    WorthQueryProductQueryControls::new(NonZeroUsize::new(1).unwrap(), &request),
                )
                .unwrap();
            let (_, source) = runtime
                .execute_application_query_one_shot(&phase, plan)
                .unwrap()
                .into_admitted_disclosed()
                .into_output_demand_source()
                .into_single_source_for_test()
                .unwrap();
            let input = Input {
                scope_key: key.to_owned(),
                incomplete: false,
            };
            let source = runtime
                .bind_application_source_expectation::<OrdinaryBinding<Schema>, _>(
                    &phase,
                    &mut admission,
                    source,
                    &input,
                )
                .unwrap();
            let bound = source.bound_source();
            let allocation = worth_execution::ExecutionAllocationPolicy::SystemAllocation;
            source
                .consume_into(runtime, &phase, &mut admission)
                .unwrap();
            let identities =
                ApplicationMutationIdentities::<Schema, OrdinaryBinding<Schema>>::encode(
                    &901, &input,
                )
                .unwrap();
            let executed = runtime
                .execute_mutation_handler::<OrdinaryBinding<Schema>>(
                    &phase,
                    &identities,
                    principal.principal_identity(),
                    admission,
                    allocation,
                )
                .unwrap();
            let HandlerResult::Completed(candidate) = executed else {
                panic!("ordinary birth handler must complete");
            };
            let (program, _) = candidate.into_parts();
            let outcome = runtime.commit_program_action_in_advancement(
                &phase,
                program,
                &identities,
                |identity| bound.bind_idempotency(identity),
                allocation,
            );
            let WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
                panic!("actual ordinary Program action must commit: {outcome:?}")
            };
            receipt
        })
        .unwrap()
}

pub fn required_read_refuses(
    runtime: &crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::Application<crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::RequiredSchema>,
) {
    type Schema = crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::RequiredSchema;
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
            let root = selected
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
                .installed_operation(KeepProduce::reference())
                .unwrap();
            let mut admission = selected
                .authorize_operation(
                    &phase,
                    &principal,
                    &root,
                    &operation,
                    Default::default(),
                    &request,
                )
                .unwrap();
            let query = runtime
                .installed_schema()
                .installed_query_binding::<PlanarReadBinding<Schema>>()
                .unwrap();
            let access = WorthQueryApplicationQueryAccessContext::new(&principal, &root);
            let plan = selected
                .admit_application_query(
                    &phase,
                    query.query(),
                    &access,
                    ApplicationQueryParameterSet::new(),
                    WorthQueryProductQueryControls::new(NonZeroUsize::new(1).unwrap(), &request),
                )
                .unwrap();
            let (_, source) = runtime
                .execute_application_query_one_shot(&phase, plan)
                .unwrap()
                .into_admitted_disclosed()
                .into_output_demand_source()
                .into_single_source_for_test()
                .unwrap();
            let input = KeepInput {
                scope_key: crate::domain_computation::primary_graph::output_lineage::ownership_oracle::optional_aspects::installation::ANCHOR.to_owned(),
                incomplete: false,
            };
            let pending = runtime
                .bind_application_source_expectation::<Binding<Schema, true>, _>(
                    &phase,
                    &mut admission,
                    source,
                    &input,
                )
                .unwrap();
            let allocation = worth_execution::ExecutionAllocationPolicy::SystemAllocation;
            pending
                .consume_into(runtime, &phase, &mut admission)
                .unwrap();
            let projected = (*runtime.mutation_projection_for_test()).project_admitted_operation(
                &phase,
                &admission,
                |reader, _| {
                    let node = reader
                        .prior_output::<OrdinaryBinding<Schema>, BornNode<Schema>>()
                        .expect("actual ordinary correspondence supplies the real live member");
                    assert_eq!(
                        reader.decision_field(&node, select_field::<_, _, _, String, _, _>(NodeRecords, OutputNode, NodeFacts, "Note")).unwrap(),
                        None
                    );
                },
                allocation,
            );
            let (_, snapshot, _) = projected.unwrap().into_parts();
            let denial = runtime
                .begin_projected_application_read_attempt(&phase, admission, snapshot, allocation)
                .and_then(|read| read.complete_projected_dependencies(&phase, allocation))
                .err()
                .expect("Required aspect omission cannot seal an admitted read");
            assert_eq!(
                denial.kind(),
                WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact,
                "actual Required-aspect read seal, after a genuine ordinary birth"
            );
        })
        .unwrap();
}
