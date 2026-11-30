use worth_relational_branch::internal_port::branch::basis_admission::descriptor_for_cell;
use worth_relational_branch::internal_port::branch::basis_retention::retain_component_basis;
use worth_relational_branch::internal_port::branch::reference::RelationalBranchReferenceCell;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_branch::internal_port::history::data::BranchId;
use worth_relational_branch::internal_port::identity::data::KindId;
use worth_relational_branch::internal_port::runtime::state::subsystems::history::HistorySubsystem;
use worth_relational_branch::internal_port::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation;
use worth_relational_branch::internal_port::schema::data::{
    runtime_descriptor_semantics_policy, EntityKindRegistration, RelationalSchemaRegistry,
    SchemaId, SchemaVersionId,
};

#[test]
fn external_checkpoint_captures_each_recovered_root_of_a_closed_branch() {
    let branch = BranchId("closed".into());
    let cell = RelationalBranchReferenceCell::empty(0, branch.clone()).unwrap();
    let history = HistorySubsystem::from_main_cell(cell.clone());
    history.branch_cells.remove(&branch).unwrap();
    history.branch_cells.retire_name(branch);

    let original_schema = RelationalSchemaRegistry::new();
    let extended_schema = original_schema
        .clone()
        .register_entity_kind(EntityKindRegistration {
            kind_id: KindId(1),
            kind_name: "fixture.entity".into(),
            schema_id: SchemaId("fixture".into()),
            schema_version_id: SchemaVersionId(1),
            aspect_contract_declarations: Default::default(),
        })
        .unwrap();
    let semantics = runtime_descriptor_semantics_policy().current_write_version();
    let roots = [original_schema, extended_schema]
        .map(|schema| RelationalBranchRoot::empty_with_schema(&schema, semantics));
    let expected = roots
        .each_ref()
        .map(|root| descriptor_for_cell(&cell, root).unwrap());
    assert_ne!(
        expected[0].schema_commitment(),
        expected[1].schema_commitment()
    );

    let instrumentation = RuntimeInstrumentation::new();
    let _leases = roots
        .into_iter()
        .zip(expected.iter())
        .map(|(root, descriptor)| {
            let basis = history
                .retention_owner
                .admit_recovered_retired_basis(descriptor.clone(), cell.identity().clone(), root)
                .unwrap();
            retain_component_basis(&history, 0, &instrumentation, &basis).unwrap()
        })
        .collect::<Vec<_>>();

    let captured = history.external_checkpoint_components();
    assert_eq!(captured.len(), expected.len());
    for descriptor in &expected {
        assert!(captured
            .iter()
            .any(|basis| basis.descriptor() == descriptor));
    }
}
