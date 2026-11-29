//! Genuine source comparison distinguishes moved and undecidable reads.

use worth_foundational::facade::AspectFieldLocator;
use worth_foundational::facade::CanonicalFieldPath;
use worth_foundational::facade::FieldKey;
use worth_foundational::facade::LocatorAuthority;
use worth_query_declaration::facade::application_schema::fragment::select_field;

use crate::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::tests::account_note;
use crate::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::tests::planned;
use crate::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::tests::rebase_at_current;
use crate::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::tests::rebase_result_at_current;
use std::sync::Arc;
use worth_query_execution::facade::application_inspection::FactlessCurrentness;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::OwnEffect;
use worth_query_execution::facade::application_inspection::OwnEffectOnReads;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::RebasedSourceFacts;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::fact::WorthQueryApplicationObservedFact;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world;

/// A source read's comparison is granted the most it can cost, so only one
/// that cannot answer leaves the commit's own effect undecidable.
#[test]
fn only_a_comparison_that_cannot_answer_is_undecidable() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let (entity, locator) = world
        .application
        .with_host_advancement(|phase| account_note(&phase, &world, "account-1"))
        .expect("the fixture read owns its installed host call");
    let kind = (*(*world.application.runtime_for_test())
        .primary_graph_for_test()
        .unwrap()
        .layout_for_test())
    .entity_kind_for_test(select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountIdentity").entity())
    .unwrap();
    let read = world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            rebase_at_current(
                &phase,
                &host_custody.borrowed_request_for_test(),
                &world,
                vec![WorthQueryApplicationObservedFact::AbsentField {
                    entity_id: entity,
                    kind,
                    locator: planned(&locator),
                }],
            )
        })
        .expect("the fixture read owns its installed host call");
    let WorthQueryApplicationObservedFact::SourceFieldRevision {
        locator: read_locator,
        native_revision,
        ..
    } = read[0].clone()
    else {
        panic!("a rebased field read is a source field revision: {read:?}");
    };
    let mut gone = entity;
    gone.generation.0 += 1;
    let gone_read = WorthQueryApplicationObservedFact::SourceFieldRevision {
        entity_id: gone,
        locator: read_locator,
        native_revision,
    };
    world
        .application
        .with_host_advancement(|phase| {
            assert_eq!(
                rebase_result_at_current(
                    &phase,
                    &phase.borrowed_request_for_test(),
                    &world,
                    vec![gone_read.clone()]
                ),
                RebasedSourceFacts::SupersededByOwnEffect {
                    facts: Arc::<[WorthQueryApplicationObservedFact]>::from([gone_read]).into(),
                    ordinals: Arc::from([0]),
                },
                "a field read whose entity is gone answers moved once its liveness check is paid"
            )
        })
        .expect("the fixture read owns its installed host call");
    let uncomparable = WorthQueryApplicationObservedFact::SourceFieldRevision {
        entity_id: entity,
        locator: AspectFieldLocator::new(
            LocatorAuthority::Authoritative,
            locator.aspect().aspect_key().clone(),
            CanonicalFieldPath::single(FieldKey::new("undeclared").unwrap()),
        ),
        native_revision,
    };
    let RebasedSourceFacts::VerificationRequired { own_effect, .. } = world
        .application
        .with_host_advancement(|phase| {
            rebase_result_at_current(
                &phase,
                &phase.borrowed_request_for_test(),
                &world,
                vec![uncomparable],
            )
        })
        .expect("the fixture read owns its installed host call")
    else {
        panic!("a field revision of a live entity's undeclared field cannot be compared");
    };
    assert_eq!(
        own_effect,
        OwnEffectOnReads::new_for_test(OwnEffect::Undecidable)
    );
    assert_eq!(
        own_effect.at_own_publication(true),
        FactlessCurrentness::Undecidable,
        "a comparison that cannot answer is denied, not refreshed"
    );
}
