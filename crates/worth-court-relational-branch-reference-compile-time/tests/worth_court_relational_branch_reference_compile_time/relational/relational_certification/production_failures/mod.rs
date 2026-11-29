#[allow(unused_imports)] use crate::relational_certification::ordinary_context::production_failures::*;
pub(crate) use {worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::compiler::compile_supply_chain_baseline, worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::compiler::compile_supply_chain_baseline_with_budget, worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::schema_vocabulary::entity_kind_id, worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::schema_vocabulary::relation_kind_id};

#[test]
fn production_schema_installation_failure_is_typed_before_mutation() {
    let program = court_program();
    let entity_kind = entity_kind_id(worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::semantic_key::EntityKind::Port);
    let mut relation = program
        .schema_registry()
        .relation_registration(relation_kind_id(worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::semantic_key::RelationKind::TerminalAtPort))
        .expect("compiled schema has a relation kind")
        .clone();
    relation.kind_id = entity_kind;
    let entity = program
        .schema_registry()
        .entity_registration(entity_kind)
        .expect("compiled schema has an entity kind")
        .clone();

    let error = worth_relational::facade::schema::RelationalSchemaRegistry::new()
        .register_entity_kind(entity)
        .expect("entity registration is valid")
        .register_relation_kind(relation)
        .expect_err("cross-domain schema kind collision must fail registration");

    assert!(matches!(
        error.class,
        worth_relational::facade::schema::SchemaRegistryErrorClass::EntityRelationKindCollision(found) if found == entity_kind
    ));
}

#[test]
fn production_transaction_failure_is_typed_before_handle_binding() {
    let host_request =
        worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let mut program = court_program();
    program.relation_specs_mut_for_test()[0].source =
        worth_relational::facade::transactions::EntityReference::Existing(
            worth_relational::facade::identity::EntityId::new(
                worth_relational::facade::identity::PartitionId::main(),
                u64::MAX,
                0,
            ),
        );

    let error = match compile_supply_chain_baseline(execution, program) {
        Ok(_) => panic!("a relation with an unknown endpoint must fail the commit"),
        Err(error) => error,
    };
    assert!(matches!(
        error,
        worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::compiler::SupplyChainCompilationError::Transaction(worth_relational::facade::transactions::TransactionCommitError::Conflict { .. })
    ));
}

#[test]
fn foreign_snapshot_observation_is_typed_and_does_not_cross_runtime() {
    let host_request =
        worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let program = court_program();
    let mut world =
        compile_supply_chain_baseline(execution, program).expect("Court world compiles");
    let foreign_runtime = worth_relational::facade::runtime::RelationalRuntimeApi::builder()
        .build()
        .expect("valid native runtime configuration");
    let foreign_snapshot = {
        let identity = foreign_runtime.main_branch_identity();
        let options = foreign_runtime
            .admit_branch_basis(&identity)
            .expect("foreign runtime owner binding");
        let transaction = foreign_runtime
            .begin_branch_transaction(
                &options,
                worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
            )
            .expect("owner-admitted transaction context");
        let commit = transaction
            .commit(execution, &foreign_runtime)
            .expect("foreign runtime no-op commit");
        commit.snapshot.clone()
    };
    assert!(world
        .runtime
        .read_truth()
        .read_snapshot(&foreign_snapshot, execution)
        .expect("fixture read request remains live")
        .is_none());
    world.handles.snapshot = foreign_snapshot;

    let error = worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::observation::observe_snapshot(
        execution,
        &world.program,
        &world.handles,
        &world.runtime,
        &world.handles.snapshot,
    )
    .expect_err("a foreign runtime snapshot must not be observed");
    assert!(matches!(
        error,
        worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::observation::ObservationError::SnapshotUnavailable
    ));
}

#[test]
fn publication_budget_failure_is_typed_and_happens_before_handle_binding() {
    let host_request =
        worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let error = match compile_supply_chain_baseline_with_budget(execution, court_program(), 1) {
        Ok(_) => panic!("an intentionally tiny publication budget must reject Court"),
        Err(error) => error,
    };
    assert!(matches!(
        error,
        worth_testkit_relational::relational_certification::ordinary_context::world::supply_chain::compiler::SupplyChainCompilationError::Transaction(worth_relational::facade::transactions::TransactionCommitError::Publication { .. })
    ));
}

#[path = "unbound_observation/mod.rs"]
pub(crate) mod unbound_observation;
