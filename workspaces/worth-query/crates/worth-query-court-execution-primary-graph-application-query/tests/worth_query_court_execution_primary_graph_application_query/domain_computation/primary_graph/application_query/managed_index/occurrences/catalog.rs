//! Distinguish Native execution catalogs for the same managed Source program.
use super::harness::zero_field_catalog;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_relational::facade::runtime::{
    custom_invariant_inventory_digest, CustomInvariantRegistration, RelationalRuntimeApi,
};

#[test]
fn native_catalogs_distinguish_scoped_dispatch_from_ordinary_index_reads() {
    let (registry, program, trigger) = zero_field_catalog();
    let [ordinary, scoped] = [false, true].map(|dispatch| {
        trigger
            .clone()
            .with_managed_index_sources(vec![program.clone()], dispatch)
            .unwrap()
    });
    let runtime = RelationalRuntimeApi::builder().build().unwrap();
    let (_, predecessor) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let cancel = CancellationSource::new();
    let host = SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), None);
    let execution = ExecutionRequest::serial(&host);
    let prepare = |rule: &CustomInvariantRegistration| {
        runtime
            .prepare_home_program_contracts(
                &execution,
                &predecessor,
                registry.clone(),
                vec![rule.clone()],
                vec![program.clone()],
            )
            .unwrap()
    };

    let ordinary_target = prepare(&ordinary);
    let scoped_target = prepare(&scoped);
    assert_eq!(
        ordinary_target.schema_digest(),
        scoped_target.schema_digest()
    );
    assert_ne!(
        ordinary_target.catalog_digest(),
        scoped_target.catalog_digest()
    );
    assert_ne!(
        custom_invariant_inventory_digest(&[ordinary]),
        custom_invariant_inventory_digest(&[scoped]),
    );
}
