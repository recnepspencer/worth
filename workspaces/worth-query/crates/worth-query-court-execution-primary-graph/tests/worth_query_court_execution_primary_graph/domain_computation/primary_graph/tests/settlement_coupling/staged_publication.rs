//! Staged Query writers retain their admission and exclusive delivery custody.
use super::admission::{account, deletion, provider, with_native};
use super::publication::{MoveAuthority, admitted_candidate};
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_execution::facade::application_home_integration::{home_world_ports, settlement_merge_publication_binding};
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::{
    WorthQueryPreparedSettlementCommit, WorthQuerySettlementPublicationDenial as Denial,
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world;
use worth_relational::facade::{mvcc::RelationalTransactionIntent, transactions as native};
use worth_runtime_world::facade::{CompositePublicationIntent, RuntimeWorldCancellationSource, RuntimeWorldPublicationOutcome};

#[test]
fn staged_settlement_refuses_a_different_decision_and_preserves_a_mismatched_delivery() {
    for foreign_plan in [true, false] {
        let world = installed_authorization_world(true, WorthQueryAdmissionClock::system());
        let account = account(&world);
        let moves = MoveAuthority::install(&world);
        let application = &world.application;
        application
            .with_host_advancement(|phase| {
                let execution = phase
                    .checked_execution_request_for(application.product_runtime())
                    .unwrap();
                let source = moves.fork(&execution, "settlement-side");
                let (coupling, moving) = moves.admit(&source);
                let provider = provider(&world);
                let lane = provider.application_branch_commit_lane(&moving);
                let _coordination = lane.enter();
                let candidate = admitted_candidate(
                    &world,
                    &execution,
                    deletion(&world, &execution, account),
                    coupling,
                    &moving,
                );
                let binding =
                    settlement_merge_publication_binding(application, &phase, moving.clone())
                        .unwrap();
                let allocation = execution.allocation_policy();
                let (proposal, prepared) = WorthQueryPreparedSettlementCommit::prepare(
                    &execution, provider, &binding, candidate, None, allocation,
                )
                .unwrap();
                let native = with_native(&world, &execution, |runtime| {
                    runtime.prepare_validated_proposal(&execution, proposal)
                })
                .unwrap();
                let (native, qualified) = prepared
                    .prepare_candidate(&execution, provider, &binding, native, allocation)
                    .unwrap();
                let cancel = RuntimeWorldCancellationSource::new();
                let ports = home_world_ports(application);
                let publication = ports.publication_port();
                let planned_move = if foreign_plan {
                    moves.admit_with_digest(&source, [9; 32]).1
                } else {
                    moving.clone()
                };
                let ready = publication
                    .prepare_without_signal(
                        planned_move,
                        CompositePublicationIntent::without_signal(
                            RelationalTransactionIntent::ordinary(),
                        )
                        .with_prepared_relational_candidate(native)
                        .with_successor_observation(),
                        &cancel.token(),
                        None,
                    )
                    .unwrap();
                if foreign_plan {
                    assert!(matches!(
                        qualified.prepare_lineage(provider, ready.planned_successor(), &binding),
                        Err(Denial::PreEffect(_))
                    ));
                    let root = ports
                        .observation_port()
                        .observe_root_product_branch()
                        .unwrap();
                    assert_eq!(root.selected_commit(), moving.selected_commit());
                    return;
                }
                let reserved = qualified
                    .prepare_lineage(provider, ready.planned_successor(), &binding)
                    .unwrap();

                let foreign = with_native(&world, &execution, |runtime| {
                    let mut txn = runtime
                        .begin_branch_transaction(
                            source.basis().relational_basis(),
                            RelationalTransactionIntent::ordinary(),
                        )
                        .unwrap();
                    txn.push_batch(
                        native::WorkerIntentBatch::new("foreign-delete").push(
                            native::MutationIntent::Entity(native::EntityMutationIntent::Delete(
                                native::DeleteEntityIntent { entity_id: account },
                            )),
                        ),
                        allocation,
                    )
                    .unwrap();
                    let proposal = txn.validate(&execution, runtime).unwrap();
                    runtime
                        .prepare_validated_proposal(&execution, proposal)
                        .unwrap()
                });
                let foreign = publication
                    .prepare_without_signal(
                        source,
                        CompositePublicationIntent::without_signal(
                            RelationalTransactionIntent::ordinary(),
                        )
                        .with_prepared_relational_candidate(foreign),
                        &cancel.token(),
                        None,
                    )
                    .unwrap();
                let RuntimeWorldPublicationOutcome::Performed(foreign) =
                    publication.execute_without_signal(execution, foreign, &cancel.token())
                else {
                    panic!("foreign branch publication performs");
                };
                let identity = foreign.attempt_identity().clone();
                let Err(Denial::ForeignPerformed(mismatch)) = reserved.finish_performed(
                    &execution,
                    provider,
                    foreign,
                    &mut Default::default(),
                ) else {
                    panic!("mismatch returns both original values");
                };
                let (reserved, foreign) = *mismatch;
                assert_eq!(foreign.attempt_identity(), &identity);
                let released = foreign
                    .component_results()
                    .retain_relational_commit_result()
                    .unwrap();
                with_native(&world, &execution, |runtime| {
                    runtime.snapshots().release_snapshot(&released.snapshot)
                })
                .unwrap();
                drop(foreign.consume());

                let RuntimeWorldPublicationOutcome::Performed(performed) =
                    publication.execute_without_signal(execution, ready, &cancel.token())
                else {
                    panic!("reserved settlement performs");
                };
                let expected = performed.commit().identity().clone();
                let published = reserved
                    .finish_performed(&execution, provider, performed, &mut Default::default())
                    .unwrap();
                assert_eq!(published.publication.composite_commit(), &expected);
            })
            .unwrap();
    }
}
