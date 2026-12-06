//! Test the Runtime pin against its actual installed index and symbol owners.
use worth_relational_publication::internal_port::visibility::materialization::read_records::reader::pinned_read::RelationalPinnedReadFixturePort as _;
use worth_relational_publication::internal_port::visibility::materialization::read_records::reader::pinned_read::RelationalPinnedReadOwnerPort as _;
use super::super::*;
use crate::config::data::CascadeDeletePolicy;
use crate::history::data::coordinates::BranchId;
use crate::identity::data::VersionId;
use crate::indexes::data::definition::DerivedIndexKind;
use crate::indexes::data::DerivedIndexBuildRequest;
use crate::tests::support::*;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, CanonicalFieldPath, LocatorAuthority};

#[test]
fn pinned_read_shares_native_custody_and_outlives_the_runtime() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<RelationalPinnedRead>();
    let host = worth_harness::facade::execution_fixture::serial_request();
    let request = ExecutionRequest::serial(&host);
    let runtime = runtime_with_declared_aspect_schema(CascadeDeletePolicy::CascadeDeleteRelations);
    let created = create_entity_outcome(&request, &runtime, "before");
    let index = runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(17),
            name: "pinned-name".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: AspectFieldLocator::new(
                    LocatorAuthority::Authoritative,
                    aspect_key("name"),
                    CanonicalFieldPath::single(field_key("name")),
                ),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })
        .expect("index fixture has identity capacity")
        .index_id;
    let (_, admitted) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    let built = runtime.index_authority().build_for_basis(
        &request,
        DerivedIndexBuildRequest {
            source_commit_id: created.commit.commit_id,
            branch_id: BranchId("main".into()),
            index_ids: vec![index],
        },
        &admitted,
    );
    assert!(built.failed_indexes.is_empty(), "{built:?}");
    let snapshot = runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    let read = runtime
        .read_truth()
        .pin_read_capability(&snapshot, &[index], &request)
        .unwrap();
    let basis =
        crate::visibility::snapshot_states::resolution::resolve_snapshot_basis(&runtime, &snapshot)
            .unwrap();
    assert!(Arc::ptr_eq(
        &read.resident_basis().basis().retain_root(),
        &basis.retain_root()
    ));
    assert!(std::ptr::eq(
        read.indexes_for_test()
            .get(&index)
            .unwrap()
            .definition
            .as_ref(),
        runtime.indexes.definition(index).unwrap().as_ref()
    ));
    let selection = runtime.indexes.select_exact_generation(
        index,
        None,
        basis.version_id(),
        read.query_context().schema_version,
    );
    let generation = selection.materialized().unwrap();
    assert!(std::ptr::eq(
        &**read
            .indexes_for_test()
            .get(&index)
            .unwrap()
            .selection
            .materialized()
            .unwrap(),
        &**generation
    ));
    let old_symbol = read.symbols().symbol("name");
    let projection = read.project_read();
    assert_eq!(projection.retain_pinning_metadata().2, read.symbols());
    runtime.services.symbols.with_write(|symbols| {
        symbols
            .intern("after-pin")
            .expect("symbol fixture has identity capacity");
    });
    assert_eq!(read.symbols().symbol("after-pin"), None);
    let continued = runtime
        .read_truth()
        .continue_snapshot_read(&read, &[index], &request)
        .expect("the scope pin still names the selected Native snapshot");
    assert_eq!(continued.snapshot(), &snapshot);
    assert_eq!(
        continued.index_generation(index),
        read.index_generation(index)
    );
    assert!(std::ptr::eq(
        &**continued.resident_basis().symbols(),
        &**read.resident_basis().symbols(),
    ));
    assert!(std::ptr::eq(
        continued.resident_basis().basis().residency(),
        read.resident_basis().basis().residency(),
    ));
    drop(continued);
    runtime
        .visibility_authority()
        .release_snapshot(&snapshot)
        .unwrap();
    assert!(matches!(
        runtime
            .read_truth()
            .continue_snapshot_read(&read, &[index], &request),
        Err(RelationalPinnedReadAdmissionDenial::SnapshotUnavailable),
    ));
    assert_eq!(projection.retain_pinning_metadata().2, read.symbols());
    assert_eq!(
        read.project_read().retain_pinning_metadata().2,
        read.symbols()
    );
    drop(basis);
    drop(runtime);
    assert_eq!(read.query_context().version_id, VersionId(1));
    assert_eq!(read.symbols().symbol("name"), old_symbol);
    assert_eq!(
        read.index_generation(index),
        Some(DerivedIndexGenerationId(1))
    );
    assert!(std::ptr::eq(
        read.schema(),
        read.resident_basis().root().schema_authority().registry()
    ));
}
