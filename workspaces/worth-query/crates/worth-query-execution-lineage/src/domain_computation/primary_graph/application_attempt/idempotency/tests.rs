use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;

use super::{
    WorthQueryApplicationIdempotencyBinding, WorthQueryIdempotencyEntityIdentity,
    WorthQueryIdempotencyScopeIdentity,
};
use crate::domain_computation::primary_graph::request_context::operation_scope_binding::WorthQueryOperationScopeBinding;

#[test]
fn correction_source_extends_intent_without_replacing_the_actual_inverse_input() {
    use super::WorthQueryRecordedIntentMatch;
    let inverse = WorthQueryApplicationIdempotencyBinding::new([1; 32], [2; 32]);
    let first = inverse
        .bind_correction_command(&[6; 32], &[3; 32])
        .bind_operation(&[5; 32]);
    let retry = inverse
        .bind_correction_command(&[6; 32], &[3; 32])
        .bind_operation(&[5; 32]);
    let different_source = inverse
        .bind_correction_command(&[6; 32], &[4; 32])
        .bind_operation(&[5; 32]);
    assert_eq!(first.key_identity(), &[6; 32]);
    assert_eq!(first.intent_identity(), inverse.intent_identity());
    assert_eq!(first.correction_identity(), Some(&[3; 32]));
    assert_eq!(
        first.match_recorded_intent(&retry.intent_text()).unwrap(),
        WorthQueryRecordedIntentMatch::Same
    );
    assert_eq!(
        first
            .match_recorded_intent(&different_source.intent_text())
            .unwrap(),
        WorthQueryRecordedIntentMatch::Drift
    );
    assert_ne!(
        first.intent_text(),
        inverse
            .bind_source(Some(&[3; 32]))
            .bind_operation(&[5; 32])
            .intent_text()
    );
}

#[test]
fn governed_proposal_is_a_private_part_of_idempotency_intent() {
    let baseline = WorthQueryApplicationIdempotencyBinding::new([1; 32], [2; 32]);
    let first = baseline.bind_governed_proposal(Some(&[3; 32]));
    let retry = baseline.bind_governed_proposal(Some(&[3; 32]));
    let drift = baseline.bind_governed_proposal(Some(&[4; 32]));

    assert_eq!(first.key_text(), retry.key_text());
    assert_eq!(first.intent_text(), retry.intent_text());
    assert_eq!(first.key_text(), drift.key_text());
    assert_ne!(first.intent_text(), drift.intent_text());
}

#[test]
fn governed_input_is_a_private_part_of_idempotency_intent() {
    let baseline = WorthQueryApplicationIdempotencyBinding::new([1; 32], [2; 32]);
    let first = baseline.bind_governed_input(Some(&[3; 32]));
    let retry = baseline.bind_governed_input(Some(&[3; 32]));
    let drift = baseline.bind_governed_input(Some(&[4; 32]));

    assert_eq!(first.key_text(), retry.key_text());
    assert_eq!(first.intent_text(), retry.intent_text());
    assert_eq!(first.key_text(), drift.key_text());
    assert_ne!(first.intent_text(), drift.intent_text());
}

#[test]
fn private_identity_slots_cannot_alias_each_other() {
    let baseline = WorthQueryApplicationIdempotencyBinding::new([1; 32], [2; 32]);
    let identity = [3; 32];
    let precondition = baseline.bind_preconditions(Some(&identity)).intent_text();
    let input = baseline.bind_governed_input(Some(&identity)).intent_text();
    let proposal = baseline
        .bind_governed_proposal(Some(&identity))
        .intent_text();

    assert_ne!(precondition, input);
    assert_ne!(precondition, proposal);
    assert_ne!(input, proposal);
}

#[test]
fn admitted_principal_and_scope_are_distinct_idempotency_components() {
    let baseline = WorthQueryApplicationIdempotencyBinding::new([1; 32], [2; 32]);
    let mut first = baseline;
    first.operation_scope_identity = Some(scope_identity(10, 20));
    let mut principal_drift = baseline;
    principal_drift.operation_scope_identity = Some(scope_identity(11, 20));
    let mut scope_drift = baseline;
    scope_drift.operation_scope_identity = Some(scope_identity(10, 21));

    assert_ne!(first.intent_text(), principal_drift.intent_text());
    assert_ne!(first.intent_text(), scope_drift.intent_text());
}

fn scope_identity(principal_slot: u64, scope_slot: u64) -> WorthQueryIdempotencyScopeIdentity {
    WorthQueryIdempotencyScopeIdentity {
        package_identity: [6; 32],
        schema_identity: [7; 32],
        principal: WorthQueryIdempotencyEntityIdentity {
            partition: 8,
            local_slot: principal_slot,
            generation: 9,
        },
        scope: WorthQueryIdempotencyEntityIdentity {
            partition: 8,
            local_slot: scope_slot,
            generation: 9,
        },
    }
}

/// A reinstall mints a new runtime authority and installation runtime, and a
/// successor installation advances the generation. None of them survives a
/// restore, so none of them may change the intent a request records.
#[test]
fn a_reinstall_at_another_runtime_or_generation_records_the_same_intent() {
    let intent = |runtime_authority, runtime_ordinal, generation, package| {
        let binding = WorthQueryOperationScopeBinding::axis_probe_scope(
            runtime_authority,
            ApplicationSchemaBindingIdentity::from_installed_parts(
                runtime_ordinal,
                generation,
                CanonicalDigestId::new(package),
                CanonicalDigestId::new([7; 32]),
            ),
            "operation-seal-of-this-installation",
            8,
            10,
            9,
            8,
            20,
            9,
        );
        WorthQueryApplicationIdempotencyBinding::new([1; 32], [2; 32])
            .bind_operation_scope(&binding)
            .intent_text()
    };
    let installed = intent(1, 1, 1, [6; 32]);

    assert_eq!(installed, intent(2, 1, 1, [6; 32]), "runtime authority");
    assert_eq!(installed, intent(1, 3, 1, [6; 32]), "installation runtime");
    assert_eq!(
        installed,
        intent(1, 1, 4, [6; 32]),
        "installation generation"
    );
    assert_eq!(installed, intent(9, 9, 9, [6; 32]), "a whole reinstall");
    assert_ne!(installed, intent(1, 1, 1, [5; 32]), "another package");
}

#[test]
fn current_intent_encoding_distinguishes_an_edit_envelope() {
    let request = WorthQueryApplicationIdempotencyBinding::new([1; 32], [2; 32]);
    let recorded = format!("v2:{}:source=-:operation=-:scope=-:precondition=-:input=-:proposal=-:conditional-definition=-", "02".repeat(32));
    assert_eq!(request.intent_text(), recorded);
    assert_eq!(
        request.match_recorded_intent(&recorded),
        Ok(super::WorthQueryRecordedIntentMatch::Same)
    );
    let key =
        worth_query_declaration::facade::application_operation::ApplicationEditEnvelopeKey::encode(
            "recorded-intent-court",
            "edit",
        )
        .unwrap();
    let envelope = request.bind_edit_envelope(
        &key.intent(
            worth_query_declaration::facade::application_operation::ApplicationEditEnvelopeOrder::DeclaredDependencies,
            &[],
        )
        .unwrap(),
    );
    assert!(envelope.intent_text().contains(":edit-envelope="));
    assert_eq!(
        envelope.match_recorded_intent(&envelope.intent_text()),
        Ok(super::WorthQueryRecordedIntentMatch::Same)
    );
    assert_eq!(
        request.match_recorded_intent(&envelope.intent_text()),
        Ok(super::WorthQueryRecordedIntentMatch::Drift)
    );
    assert_eq!(
        envelope.match_recorded_intent(&recorded),
        Ok(super::WorthQueryRecordedIntentMatch::Drift)
    );
}
