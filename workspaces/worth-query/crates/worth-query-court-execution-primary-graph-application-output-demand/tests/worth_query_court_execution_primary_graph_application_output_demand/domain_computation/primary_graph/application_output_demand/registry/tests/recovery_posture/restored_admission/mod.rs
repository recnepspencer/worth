use crate::domain_computation::primary_graph::application_output_demand::registry::tests::recovery_posture::*;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_output_demand::registry::DemandAdmissionKind;
use worth_query_execution::facade::domain_computation::WorthQueryOperationScopeEntityBinding as Scope;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::{
    output_lineage::registry_fixture::recorded_settlements,
    tests::fixture::world_installation::installed_authorization_world,
};
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;
use worth_runtime_world::facade::ProductBranchObservation;

fn product_observation() -> ProductBranchObservation {
    let world = installed_authorization_world(true, WorthQueryAdmissionClock::system());
    world
        .application
        .product_runtime()
        .admit_product_branch_for_test(
            world
                .application
                .product_runtime()
                .default_branch_for_test(),
        )
        .expect("the fixture's default product occurrence is live")
        .observation_for_test()
        .clone()
}

#[test]
fn repeated_restored_admission_joins_one_semantic_source_record() {
    let observation = product_observation();
    let occurrence = observation.lifecycle_incarnation();
    let scope = worth_query_execution::facade::domain_computation::WorthQueryOperationScopeEntityBinding::from_entity(
        root(1),
    );
    let registry = WorthQueryOutputDemandRegistry::default();
    let restored = restored_output(observation, scope);

    let (_lineage, settlement) =
        worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::output_lineage::registry_fixture::recorded_settlement();
    let (first, inserted) = registry
        .admit_restored_for_test(
            key_with_identity("restored", 1, 1, 80),
            scope,
            occurrence,
            DemandAdmissionKind::Ordinary,
            restored.clone(),
            &settlement,
            None,
        )
        .expect("the recovered output admits its first demand");
    let (second, reinserted) = registry
        .admit_restored_for_test(
            key_with_identity("restored", 2, 1, 80),
            scope,
            occurrence,
            DemandAdmissionKind::Ordinary,
            restored,
            &settlement,
            None,
        )
        .expect("a later observation joins the recovered semantic source");

    assert!(inserted);
    assert!(!reinserted);
    assert_eq!((*first.key_for_test()), (*second.key_for_test()));
    assert_eq!(
        (*(*registry.state_for_test())
            .lock()
            .unwrap()
            .records_for_test())
        .len_for_test(),
        1
    );
    assert_eq!(registry.accepted_checkpoint_identities_for_test().len(), 1);
    assert!(
        registry.posts_settlement_for_test(&settlement).unwrap(),
        "a dependent claims the restored output through its posted settlement"
    );
}

#[test]
fn restoring_newer_checkpoints_retires_unheld_semantic_rows() {
    let observation = product_observation();
    let occurrence = observation.lifecycle_incarnation();
    let scope = Scope::from_entity(root(1));
    let registry = WorthQueryOutputDemandRegistry::default();
    let upstream = key("upstream", 1, 2);
    let (_lineage, settlements) = recorded_settlements(&[[1; 32], [2; 32], [3; 32]]);
    let first_key = key_with_identity("restored", 1, 1, 80);
    let (first, _) = registry
        .admit_restored_for_test(
            first_key.clone(),
            scope,
            occurrence,
            DemandAdmissionKind::Ordinary,
            restored_output(observation.clone(), scope),
            &settlements[0],
            None,
        )
        .expect("first checkpoint admits");
    {
        let mut state = registry.state_for_test().lock().unwrap();
        let records = state.records_mut_for_test();
        let mut claimed = record(occurrence, DemandState::Admitted, 0);
        *claimed.framework_required_count_mut_for_test() = 1;
        records
            .values_mut_for_test()
            .next()
            .unwrap()
            .prerequisites_mut_for_test()
            .push(Arc::new(upstream.clone()));
        records.insert_for_test(upstream.clone(), claimed);
    }
    drop(first);

    for (generation, settlement) in (2..).zip(&settlements[1..]) {
        let current = key_with_identity("restored", generation, 1, 80);
        let (interest, adopted) = registry
            .admit_restored_for_test(
                current.clone(),
                scope,
                occurrence,
                DemandAdmissionKind::Ordinary,
                restored_output(observation.clone(), scope),
                settlement,
                None,
            )
            .expect("new checkpoint admits");
        assert!(adopted);
        assert_eq!(interest.key_for_test(), &current);
        assert!(registry.posts_settlement_for_test(settlement).unwrap());
        let state = registry.state_for_test().lock().unwrap();
        let records = state.records_for_test();
        assert_eq!(
            records.len_for_test(),
            2,
            "only the upstream and current row remain"
        );
        assert!(!records.contains_key_for_test(&first_key));
        assert_eq!(*records[&upstream].framework_required_count_for_test(), 0);
        assert!(records[&current].prerequisites_for_test().is_empty());
        let postings = records[&current].settlements_for_test();
        assert_eq!(postings.last(), Some(settlement));
        assert!(
            postings.contains(&settlements[0]),
            "the earlier exact address follows the replacement"
        );
        drop(state);
        drop(interest);
    }
}

#[test]
fn a_newer_checkpoint_waits_for_an_active_semantic_source() {
    let observation = product_observation();
    let occurrence = observation.lifecycle_incarnation();
    let scope = Scope::from_entity(root(1));
    let registry = WorthQueryOutputDemandRegistry::default();
    let older = key_with_identity("restored", 1, 1, 80);
    let (active, _) = registry
        .admit_for_test(
            older.clone(),
            None,
            scope,
            occurrence,
            DemandAdmissionKind::Ordinary,
            None,
            None,
        )
        .expect("earlier demand admits");
    assert!(matches!(
        registry.begin_for_test(&active),
        WorthQueryOutputDemandAdvanceAdmission::Schedule(_)
    ));
    let (_lineage, settlements) = recorded_settlements(&[[1; 32]]);
    let successor = key_with_identity("restored", 2, 1, 80);
    let restore = || {
        registry.admit_restored_for_test(
            successor.clone(),
            scope,
            occurrence,
            DemandAdmissionKind::Ordinary,
            restored_output(observation.clone(), scope),
            &settlements[0],
            None,
        )
    };
    let Err(denial) = restore() else {
        panic!("the earlier driver's claim must be respected");
    };
    assert_eq!(
        denial.kind(),
        WorthQueryOutputDemandDenialKind::SchedulingDeferred
    );
    assert!(!registry.posts_settlement_for_test(&settlements[0]).unwrap());
    assert!(matches!(
        registry.begin_for_test(&active),
        WorthQueryOutputDemandAdvanceAdmission::Pending
    ));
    registry.finish_scheduling_for_test(
        &active,
        None,
        &mut Ok(WorthQueryOutputSchedulingResult::Deferred),
    );

    let (restored, adopted) = restore().expect("releasing the older driver allows restoration");
    assert!(adopted);
    assert_eq!(restored.key_for_test(), &successor);
    assert!(
        matches!(registry.begin_for_test(&active), WorthQueryOutputDemandAdvanceAdmission::Failed(denial)
        if denial.kind() == WorthQueryOutputDemandDenialKind::Superseded)
    );
    drop(active);
    assert!(!registry
        .state_for_test()
        .lock()
        .unwrap()
        .records_for_test()
        .contains_key_for_test(&older));
}

pub fn restored_output(
    observation: worth_runtime_world::facade::ProductBranchObservation,
    scope: worth_query_execution::facade::domain_computation::WorthQueryOperationScopeEntityBinding,
) -> worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_output_demand::registry::restoration::WorthQueryRestoredAcceptedOutput{
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_output_demand::registry::restoration::WorthQueryRestoredAcceptedOutput::new_for_test(worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_output_demand::registry::accepted_checkpoint_identity::WorthQueryAcceptedOutputCheckpointIdentity::new_for_test(worth_relational::facade::mvcc::RequiredOutputProducingImplementation::from_checkpoint([0x11; 16], [0x22; 32]).unwrap(), ("restored".to_owned()).into(), worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_output_demand::registry::accepted_checkpoint_identity::WorthQueryAcceptedOutputCheckpointPosture::Performed, [0x55; 32], scope, [0x66; 32], None, [0x77; 32], (Vec::new()).into(), None, 0, None), Arc::new(
            worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::effect_program::output_correspondence::WorthQueryApplicationOutputCorrespondence::default(),
        ), observation, scope, worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_query::observed_source::source_identity::identity_kind::WorthQueryCheckpointSourceIdentity::new_for_test([0x55; 32]), Arc::<[_]>::from([]).into(), None)
}
