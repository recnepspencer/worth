//! Real issued sessions isolate the native snapshot and cached-root guards.

use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_query::derived_view::reconstruction_denial as denial;
use worth_query_execution::facade::domain_computation::WorthQueryManagedDerivedViewDenial as Denial;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_query::read_execution::read_plan::ReadPlan;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::PublicScopedAccountSummaryQuery;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationQueryAccessContext;
use worth_query_execution::facade::domain_computation::WorthQueryPrincipalResolutionMode;
use worth_query_execution::facade::domain_computation::WorthQueryProductQueryControls;
use worth_query_execution::facade::application_inspection::WorthQueryManagedGraphReadDenial;
use std::num::NonZeroUsize;
use std::time::Duration;
use worth_query_declaration::facade::application_query::ApplicationQueryParameterSet;
use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
use worth_query_installation::facade::ApplicationScalarValueBinding;
use worth_relational::facade::transactions::AspectFieldPatch;
use worth_relational::facade::transactions::EntityMutationIntent;
use worth_relational::facade::transactions::MutationIntent;
use worth_relational::facade::transactions::UpdateEntityFieldsIntent;
use worth_relational::facade::transactions::WorkerIntentBatch;

#[test]
fn initial_pin_refuses_another_issued_sessions_snapshot() {
    check(0);
}
#[test]
fn rebound_pin_reads_the_members_own_version_after_a_commit() {
    check(1);
}
#[test]
fn rebound_pin_checks_the_native_version_even_with_matching_cached_basis() {
    check(2);
}
#[test]
fn rebound_pin_checks_cached_basis_even_with_matching_native_version() {
    check(3);
}
#[test]
fn cancelled_pin_returns_the_stop_to_reconstruction() {
    check(4);
}

pub fn check(case: usize) {
    let _observation =
        worth_query_execution::facade::domain_computation::WorthQueryExecutionObservation::install_on_this_thread();
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let scope = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &scope);
    world
        .application
        .with_host_advancement(|phase| {
            let host = phase.test_host_request_for_test();
            let execution = host.borrowed_request_for_test();
            let old = world.selected_product(&host);
            let principal = old
                .resolve_authenticated_principal(
                    &phase,
                    &world.binding,
                    &external,
                    &scope,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let root = old
                .resolve_entity(
                    &phase,
                    select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountStatus"),
                    "open".to_owned(),
                    &scope,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let access = WorthQueryApplicationQueryAccessContext::new(&principal, &root);
            let query = world
                .application
                .installed_schema()
                .certification_query(PublicScopedAccountSummaryQuery::reference())
                .unwrap();
            let controls =
                || WorthQueryProductQueryControls::new(NonZeroUsize::new(10).unwrap(), &scope);
            let admit = || {
                old.retain_selection_for_test(&execution)
                    .unwrap()
                    .admit_application_query(
                        &phase,
                        &query,
                        &access,
                        ApplicationQueryParameterSet::new(),
                        controls(),
                    )
                    .unwrap()
            };
            let first = admit();
            let first_read = first
                .graph_work
                .prepare_query_read_for_test(
                    (*first.basis_for_test()).identity(),
                    &execution,
                    (*first.basis_for_test()).snapshot_handle(),
                    |_| vec![],
                )
                .unwrap();
            let mut pin = first_read.retained_pin();
            drop(first_read);
            let same_root = admit();
            let reused = same_root
                .graph_work
                .prepare_query_read_from_pin_for_test(
                    (*same_root.basis_for_test()).identity(),
                    &execution,
                    (*same_root.basis_for_test()).snapshot_handle(),
                    &pin,
                    |_| panic!("equal-root rebind contacted the owner"),
                )
                .unwrap();
            assert!(std::sync::Arc::ptr_eq(&pin, &reused.retained_pin()));
            drop(reused);
            if case == 0 {
                assert_ne!(
                    (*first.basis_for_test()).identity().snapshot_id(),
                    (*same_root.basis_for_test()).identity().snapshot_id()
                );
                let refusal = first.graph_work.prepare_query_read_for_test(
                    (*first.basis_for_test()).identity(),
                    &execution,
                    (*same_root.basis_for_test()).snapshot_handle(),
                    |_| vec![],
                );
                assert_eq!(
                    refusal.map(|_| ()),
                    Err(WorthQueryManagedGraphReadDenial::ForeignBasis)
                );
                return;
            }
            if case == 4 {
                let cancellation = worth_execution::CancellationSource::new();
                let serial = worth_execution::SerialRequest::from_memory(
                    worth_execution::SerialMemoryBudget::new(None),
                    cancellation.token(),
                    None,
                );
                cancellation.cancel();
                let request = worth_execution::ExecutionRequest::serial(&serial);
                let cause = match first.graph_work.prepare_query_read_for_test(
                    (*first.basis_for_test()).identity(),
                    &request,
                    (*first.basis_for_test()).snapshot_handle(),
                    |_| vec![],
                ) {
                    Err(cause) => cause,
                    Ok(_) => panic!("cancelled pin was admitted"),
                };
                assert_eq!(
                    denial::session(cause, root.entity_id_for_test(), &ReadPlan::of(&first)),
                    Denial::Cancelled
                );
                return;
            }
            let graph = (*(*world.application.runtime_for_test()).primary_provider_for_test())
                .graph_for_test();
            let label = select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountLabel");
            let locator = (*graph.layout_for_test())
                .field_locator_for_test(label.entity(), label.aspect(), label.field())
                .unwrap()
                .clone();
            publish_relational_mutation(
                &execution,
                &world,
                WorkerIntentBatch::new("changed-pinned-member").push(MutationIntent::Entity(
                    EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                        entity_id: root.entity_id_for_test(),
                        fields: AspectFieldPatch::from(std::collections::BTreeMap::from([(
                            locator,
                            StringApplicationValueBinding::encode(&"after-commit".to_owned())
                                .unwrap(),
                        )]))
                        .into(),
                    }),
                )),
            );
            let current = world.selected_product(&host);
            let later = current
                .retain_selection_for_test(&execution)
                .unwrap()
                .admit_application_query(
                    &phase,
                    &query,
                    &access,
                    ApplicationQueryParameterSet::new(),
                    controls(),
                )
                .unwrap();
            assert_ne!(
                (*first.basis_for_test()).identity().descriptor(),
                (*later.basis_for_test()).identity().descriptor()
            );
            assert_ne!(
                (*first.basis_for_test()).snapshot_handle().version_id(),
                (*later.basis_for_test()).snapshot_handle().version_id()
            );
            // Unit-owner substitutions isolate otherwise correlated guard inputs.
            // All reads, snapshots and bases here were genuinely issued by these sessions.
            if case == 2 {
                std::sync::Arc::get_mut(&mut pin)
                    .unwrap()
                    .replace_basis_for_test((*later.basis_for_test()).identity().clone());
            } else if case == 3 {
                let fresh = later
                    .graph_work
                    .prepare_query_read_for_test(
                        (*later.basis_for_test()).identity(),
                        &execution,
                        (*later.basis_for_test()).snapshot_handle(),
                        |_| vec![],
                    )
                    .unwrap();
                pin = fresh.retained_pin();
                drop(fresh);
                std::sync::Arc::get_mut(&mut pin)
                    .unwrap()
                    .replace_basis_for_test((*first.basis_for_test()).identity().clone());
            }
            let visits = std::cell::Cell::new(0);
            let rebound = later
                .graph_work
                .prepare_query_read_from_pin_for_test(
                    (*later.basis_for_test()).identity(),
                    &execution,
                    (*later.basis_for_test()).snapshot_handle(),
                    &pin,
                    |_| {
                        visits.set(visits.get() + 1);
                        vec![]
                    },
                )
                .unwrap();
            assert_eq!(visits.get(), 1);
            assert_eq!(
                rebound.retained_pin().basis_for_test(),
                (*later.basis_for_test()).identity()
            );
            let (actual, _) = rebound
                .execute_for_test(&execution, |native, _| native.snapshot().version_id())
                .unwrap();
            assert_eq!(
                actual,
                (*later.basis_for_test()).snapshot_handle().version_id()
            );
        })
        .unwrap();
}
