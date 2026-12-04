//! Successful empty family reads must wake through verified root readmission.
use std::time::Duration;

use super::{currentness, register, request_recording::{account_witness, primed_output}, *};
use worth_query_declaration::facade::application_operation::ApplicationMutationOutputPosture;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::{
    application_attempt::effect_program::output_correspondence::{
        WorthQueryApplicationOutputCorrespondence, WorthQueryCheckpointOutputRole,
    },
    application_query::observed_source::source_identity::identity_kind::WorthQueryCheckpointSourceIdentity,
    output_lineage::{
        invalidation::{full_verification::FullVerificationDecision, reestablishment::ReadmittedNode},
        recorded_source_identity::RecordedSourceIdentity,
        source_facts::RetainedSourceFacts,
    },
};
use worth_query_execution::facade::{
    application_contribution::{WorthQueryProducerApplicability, WorthQueryProducerOutputFamily},
    domain_computation::{WorthQueryCurrentOutputSelection, WorthQueryOperationScopeEntityBinding},
};
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::{
    application_queries::AccountSummaryResult,
    authorization_world_installation::AuthorizationWorld,
    current_output_source::TestAccountSourceBinding, Account, AccountPolicy, ExecutionRecords,
    IdentityExecutionSchema, TouchAccountOperation,
};

struct Family;

impl WorthQueryProducerOutputFamily<IdentityExecutionSchema> for Family {
    type Source = TestAccountSourceBinding;
    type Entity = Account;

    const IDENTITY: &'static str = "court-current-selection";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[];

    fn profile_kind(_: &AccountSummaryResult) -> &'static str {
        "account"
    }
}

struct ProducerOutput;

#[test]
fn a_first_readmitted_output_invalidates_an_empty_consumer_and_its_leaf() {
    check_readmission(&["unrelated"], false, false);
}

#[test]
fn two_readmitted_outputs_invalidate_an_empty_consumer_and_its_leaf() {
    check_readmission(&["unrelated", "open"], false, false);
}

#[test]
fn retiring_one_ambiguous_output_reselects_the_surviving_member() {
    check_readmission(&["unrelated", "open"], true, false);
}

#[test]
fn a_readmitted_non_root_invalidates_an_empty_consumer() {
    check_readmission(&["unrelated"], false, true);
}

fn check_readmission(readmitted_statuses: &[&str], retire_one: bool, non_root: bool) {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    world.application.with_host_advancement(|phase| {
        let (scope_entity, named_output) = primed_output(&phase, &world);
        let host = phase.test_host_request_for_test();
        let execution = &host.borrowed_request_for_test();
        let selected = world.selected_product(&host);
        let graph = world.application.runtime_for_test().primary_graph_for_test().unwrap();
        let handle = graph.integration_handle_for_test();
        let owner = handle.source_owner_for_test().invalidation_owner_for_test();
        install_family(&world);

        let project = || observe(&world, &phase);
        let (before, facts, upstream) = project();
        let selection_ordinal = selection_fact_ordinal(&facts);
        let mut replay = replay::SelectionReplay::default();
        assert_eq!(before, []);

        let consumer = RecordedSettlementIdentity::retain_for_test(
            named_output.source_for_test(), named_output.coordinate_for_test(), 1,
        );
        let leaf = RecordedSettlementIdentity::retain_for_test(
            named_output.source_for_test(), named_output.coordinate_for_test(), 2,
        );
        let mut expected = readmitted_statuses.iter().map(|status| {
            selected.resolve_entity(
                &phase,
                select_field::<_, _, _, String, _, _>(ExecutionRecords, Account, AccountPolicy, "AccountStatus"),
                (*status).to_owned(), &live_scope(), WorthQueryPrincipalResolutionMode::Ordinary,
            ).unwrap().entity_id_for_test()
        }).collect::<Vec<_>>();
        expected.sort_unstable();

        handle.with_runtime(execution, |runtime| {
            let snapshot = selected.application_basis_for_test().snapshot_handle();
            let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
            let witness = account_witness(execution, &world, runtime, snapshot, scope_entity);
            register(owner, Arc::clone(&consumer), Arc::clone(&facts), &head, upstream);
            register(owner, Arc::clone(&leaf), Arc::from([]), &head, OrdSet::unit(Arc::clone(&consumer)));
            assert!(matches!(currentness(owner, &head, &consumer), SourceSettlementCurrentness::Clean));

            let verify = || {
                owner.capture_full_verification_for_test(runtime, snapshot, &head).unwrap()
                    .verify_root_for_test(execution, &consumer, witness.get())
                    .unwrap()
            };
            assert_eq!(verify(), FullVerificationDecision::Current);

            let (_, product, _) = world.selected_product(&host).into_parts_for_test();
            let mut before_posting = FullVerificationDecision::Current;
            let mut first = None;
            for (index, entity) in expected.iter().enumerate() {
                let mut node = record_member(
                    &world, execution, runtime, snapshot, product.observation_for_test(),
                    scope_entity, *entity, u8::try_from(index).unwrap(),
                    Arc::from([WorthQueryApplicationObservedFact::SourceEntity { entity_id: scope_entity }]),
                );
                if index == 0 {
                    before_posting = verify();
                }
                let identity = Arc::clone(&node.identity);
                first.get_or_insert_with(|| Arc::clone(&identity));
                let chain = if non_root {
                    node.upstream.insert(Arc::clone(&named_output));
                    vec![ReadmittedNode {
                        identity: Arc::clone(&named_output),
                        facts: RetainedSourceFacts::for_test_for_test(false, Arc::from([])).for_comparison().unwrap(),
                        witness: Arc::clone(&witness),
                        upstream: OrdSet::new(),
                    }, node]
                } else {
                    vec![node]
                };
                assert!(owner.post_readmitted_chain(runtime, snapshot, &head, &chain).unwrap());
                replay.observe_publication(owner, &head, &identity, *entity);
            }
            let after = verify();
            let marked = matches!(currentness(owner, &head, &consumer), SourceSettlementCurrentness::Dirty(_));
            let propagated = matches!(currentness(owner, &head, &leaf), SourceSettlementCurrentness::PendingUpstream(_));
            assert_eq!(
                (before_posting, after, marked, propagated),
                (FullVerificationDecision::Changed, FullVerificationDecision::Changed, true, true),
            );
            let late = RecordedSettlementIdentity::retain_for_test(
                named_output.source_for_test(), named_output.coordinate_for_test(), 4,
            );
            register(owner, Arc::clone(&late), facts, &head, OrdSet::new());
            assert!(matches!(currentness(owner, &head, &late), SourceSettlementCurrentness::Dirty(_)));
            if expected.len() == 2 {
                let first = first.unwrap();
                owner.retain_output_selection_visibility(head.branch_id(), &first);
                replay.observe_publication(owner, &head, &first, expected[0]);
            }
            replay.publication(scope_entity, &consumer, selection_ordinal, marked, after);
        });
        let (answer, facts, upstream) = project();
        assert_eq!(answer, expected);
        if retire_one {
            let selection_ordinal = selection_fact_ordinal(&facts);
            let successor = RecordedSettlementIdentity::retain_for_test(
                named_output.source_for_test(), named_output.coordinate_for_test(), 3,
            );
            handle.with_runtime(execution, |runtime| {
                let snapshot = selected.application_basis_for_test().snapshot_handle();
                let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
                register(owner, Arc::clone(&successor), facts, &head, upstream);
                assert!(matches!(currentness(owner, &head, &successor), SourceSettlementCurrentness::Clean));
            });
            let retired = *expected.iter().find(|entity| **entity != scope_entity).unwrap();
            use worth_relational::facade::transactions::DeleteEntityIntent;
            use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation;
            publish_relational_mutation(execution, &world, WorkerIntentBatch::new("retire-family-candidate").push(
                MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent { entity_id: retired })),
            ));
            let new = world.selected_product(&host);
            let (marked, oracle) = handle.with_runtime(execution, |runtime| {
                let snapshot = new.application_basis_for_test().snapshot_handle();
                let head = runtime.read_truth().positioned_snapshot(snapshot).unwrap();
                let marked = matches!(currentness(owner, &head, &successor), SourceSettlementCurrentness::Dirty(_) | SourceSettlementCurrentness::PendingUpstream(_));
                assert!(marked);
                let witness = account_witness(execution, &world, runtime, snapshot, scope_entity);
                let oracle = owner.capture_full_verification_for_test(runtime, snapshot, &head).unwrap()
                    .verify_root_for_test(execution, &successor, witness.get()).unwrap();
                assert_eq!(oracle, FullVerificationDecision::Changed);
                (marked, oracle)
            });
            let surviving = project().0;
            assert_eq!(surviving, [scope_entity]);
            replay.retirement(scope_entity, retired, &surviving, (successor.slot(), selection_ordinal), marked, oracle);
        }
    }).unwrap();
}

type Phase<'a> =
    worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'a>;
type ObservedFacts = Arc<[WorthQueryApplicationObservedFact]>;
type Upstream = OrdSet<Arc<RecordedSettlementIdentity>>;

fn observe(
    world: &AuthorizationWorld,
    phase: &Phase<'_>,
) -> (Vec<EntityId>, ObservedFacts, Upstream) {
    let host = phase.test_host_request_for_test();
    let selected = world.selected_product(&host);
    let request = live_scope();
    let external = world.authenticate("alice", Duration::from_secs(60), &request);
    let principal = selected
        .resolve_authenticated_principal(
            phase,
            &world.binding,
            &external,
            &request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap();
    let scope = selected
        .resolve_entity(
            phase,
            select_field::<_, _, _, String, _, _>(
                ExecutionRecords,
                Account,
                AccountPolicy,
                "AccountStatus",
            ),
            "open".to_owned(),
            &request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap();
    let operation = world
        .application
        .installed_schema()
        .installed_operation(TouchAccountOperation::reference())
        .unwrap();
    let admission = selected
        .authorize_operation(
            phase,
            &principal,
            &scope,
            &operation,
            Default::default(),
            &request,
        )
        .unwrap();
    let (answer, snapshot, _) = world
        .invariant
        .project_admitted_operation(
            phase,
            &admission,
            |reader, scope| match reader.current_output::<Family, Account>(scope).unwrap() {
                WorthQueryCurrentOutputSelection::Missing => Vec::new(),
                WorthQueryCurrentOutputSelection::Unique(entity) => {
                    vec![*entity.entity_id_for_test()]
                }
                WorthQueryCurrentOutputSelection::Ambiguous(entities) => entities
                    .iter()
                    .map(|entity| *entity.entity_id_for_test())
                    .collect(),
                WorthQueryCurrentOutputSelection::ObsoleteSource => panic!("live source"),
            },
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .unwrap()
        .into_parts();
    let (_, _, _, facts, consumed) = snapshot.into_lease_and_realized_scope();
    let upstream = consumed
        .iter()
        .map(|evidence| Arc::clone(evidence.identity()))
        .collect();
    let mut answer = answer;
    answer.sort_unstable();
    let facts = facts
        .map(|facts| Arc::from(facts.into_values().collect::<Vec<_>>()))
        .unwrap_or_default();
    (answer, facts, upstream)
}

fn install_family(world: &AuthorizationWorld) {
    let graph = world
        .application
        .runtime_for_test()
        .primary_graph_for_test()
        .unwrap();
    let handle = graph.integration_handle_for_test();
    let binding = TypeId::of_for_test::<ProducerOutput>();
    {
        let mut lineage = handle.output_lineage.lock().unwrap();
        lineage.fixture_binding(binding, "CurrentSelectionProducerOutput");
        lineage.install_output_families_for_test(BTreeMap::from([(
            Family::IDENTITY.to_owned().into(),
            vec![(binding, "account".to_owned())],
        )]));
    }
}

fn record_member(
    world: &AuthorizationWorld,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    product: &worth_runtime_world::facade::ProductBranchObservation,
    scope_entity: EntityId,
    entity: EntityId,
    index: u8,
    facts: ObservedFacts,
) -> ReadmittedNode {
    let graph = world
        .application
        .runtime_for_test()
        .primary_graph_for_test()
        .unwrap();
    let handle = graph.integration_handle_for_test();
    let binding = TypeId::of_for_test::<ProducerOutput>();
    let facts = RetainedSourceFacts::for_test_for_test(false, facts);
    let correspondence = Arc::new(
        WorthQueryApplicationOutputCorrespondence::from_checkpoint_roles_for_test(
            binding,
            binding,
            std::iter::empty(),
            &[WorthQueryCheckpointOutputRole::new_for_test(
                "account".to_owned(),
                ApplicationMutationOutputPosture::Preserve,
                "Account".to_owned(),
                entity,
            )],
            |_| Some(TypeId::of_for_test::<Account>()),
            execution,
        )
        .unwrap(),
    );
    let witness = account_witness(execution, world, runtime, snapshot, entity);
    let restored = handle
        .output_lineage
        .lock()
        .unwrap()
        .record_restoration_for_test(
            binding,
            world
                .application
                .runtime_for_test()
                .authority_identity_for_test()
                .as_u64(),
            world
                .application
                .installed_schema_for_test()
                .binding_identity(),
            WorthQueryOperationScopeEntityBinding::from_entity(scope_entity),
            product,
            correspondence,
            RecordedSourceIdentity::Checkpoint(WorthQueryCheckpointSourceIdentity::new_for_test(
                [0x21; 32],
            )),
            [index; 32],
            None,
            [0x22; 32],
            facts,
            Some(Arc::clone(&witness)),
            None,
            None,
        )
        .unwrap();
    ReadmittedNode {
        identity: restored.identity,
        facts: restored.facts.for_comparison().unwrap(),
        witness,
        upstream: OrdSet::new(),
    }
}

mod committed_consumer;
mod edge_cases;
mod registration_lateness;

mod replay;

fn selection_fact_ordinal(facts: &ObservedFacts) -> usize {
    facts
        .iter()
        .position(|fact| {
            matches!(
                fact,
                WorthQueryApplicationObservedFact::CurrentOutput { .. }
            )
        })
        .expect("the observation retains its selection fact")
}
