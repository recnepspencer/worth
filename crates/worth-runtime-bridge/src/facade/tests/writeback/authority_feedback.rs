use super::support::*;

#[test]
fn runtime_rejects_authority_execution_when_no_writeback_authority_is_bound() {
    let runtime = runtime(BridgeRuntimePolicy::default());
    let declaration = writeback_declaration(
        BridgeWritebackDeclarationIdentity::admit_bridge_owned("writeback:missing-authority"),
        BridgeRequestKind::Authoritative,
        BridgeWritebackRequestMode::WritebackCapable,
        "missing-authority",
    );
    let contract = runtime
        .admit_writeback_declaration(declaration)
        .expect("writeback declaration should admit");
    let effect = runtime.lower_writeback_effect(
        &contract,
        &causality_basis(
            BridgeWritebackCausalityIdentity::admit_bridge_owned("causality:missing-authority"),
            "commit-a",
        ),
        BridgeWritebackEffectIdentity::admit_bridge_owned("effect:missing-authority"),
        writeback_effect_intent(
            BridgeWritebackEffectClass::ProjectedStateDiff,
            "missing-authority",
        ),
    );
    let idempotence = runtime.classify_writeback_idempotence(
        &effect,
        &contract,
        &truth_state_basis(&effect),
        BridgeWritebackIdempotenceIdentity::admit_bridge_owned("idempotence:missing-authority"),
        BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression,
    );

    let error = runtime
        .execute_writeback_authority(&contract, &effect, &idempotence)
        .expect_err("missing authority binding must fail closed");

    assert_eq!(error.kind(), BridgeWritebackErrorKind::AuthorityDenied);
}

#[test]
fn runtime_classifies_matching_feedback_as_canonical_noop() {
    let runtime = runtime_with_writeback_authority(BridgeRuntimePolicy::default());
    let declaration = writeback_declaration(
        BridgeWritebackDeclarationIdentity::admit_bridge_owned("writeback:loop-classification"),
        BridgeRequestKind::Authoritative,
        BridgeWritebackRequestMode::WritebackCapable,
        "loop-classification",
    );
    let contract = runtime
        .admit_writeback_declaration(declaration)
        .expect("writeback declaration should admit");
    let causality = causality_basis(
        BridgeWritebackCausalityIdentity::admit_bridge_owned("causality:loop-classification"),
        "commit-a",
    );
    let effect = runtime.lower_writeback_effect(
        &contract,
        &causality,
        BridgeWritebackEffectIdentity::admit_bridge_owned("effect:loop-classification"),
        writeback_effect_intent(
            BridgeWritebackEffectClass::ProjectedStateDiff,
            "loop-classification",
        ),
    );
    let idempotence = runtime.classify_writeback_idempotence(
        &effect,
        &contract,
        &truth_state_basis(&effect),
        BridgeWritebackIdempotenceIdentity::admit_bridge_owned("idempotence:loop-classification"),
        BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression,
    );
    let feedback_provenance = runtime.derive_writeback_feedback_provenance(&effect);
    let feedback_context =
        crate::facade::BridgeWritebackFeedbackContext::from_provenance(&feedback_provenance);

    let loop_prevention =
        runtime.classify_writeback_loop_prevention(&effect, &idempotence, Some(&feedback_context));

    assert_eq!(
        loop_prevention.disposition(),
        BridgeWritebackLoopDisposition::CanonicalNoop
    );
    assert_eq!(
        loop_prevention.current_feedback_provenance().digest(),
        feedback_provenance.digest()
    );
    assert_eq!(
        loop_prevention
            .incoming_feedback_context()
            .expect("matching feedback must retain incoming feedback context")
            .digest(),
        feedback_context.digest()
    );
    assert_eq!(loop_prevention.idempotence().digest(), idempotence.digest());
}

#[test]
fn runtime_suppresses_matching_feedback_before_authority_execution() {
    let runtime = runtime_with_writeback_authority(BridgeRuntimePolicy::default());
    let declaration = writeback_declaration(
        BridgeWritebackDeclarationIdentity::admit_bridge_owned("writeback:feedback-suppression"),
        BridgeRequestKind::Authoritative,
        BridgeWritebackRequestMode::WritebackCapable,
        "feedback-suppression",
    );
    let contract = runtime
        .admit_writeback_declaration(declaration)
        .expect("writeback declaration should admit");
    let causality = causality_basis(
        BridgeWritebackCausalityIdentity::admit_bridge_owned("causality:feedback-suppression"),
        "commit-a",
    );
    let effect = runtime.lower_writeback_effect(
        &contract,
        &causality,
        BridgeWritebackEffectIdentity::admit_bridge_owned("effect:feedback-suppression"),
        writeback_effect_intent(
            BridgeWritebackEffectClass::ProjectedStateDiff,
            "feedback-suppression",
        ),
    );
    let idempotence = runtime.classify_writeback_idempotence(
        &effect,
        &contract,
        &truth_state_basis(&effect),
        BridgeWritebackIdempotenceIdentity::admit_bridge_owned("idempotence:feedback-suppression"),
        BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression,
    );
    let feedback_provenance = runtime.derive_writeback_feedback_provenance(&effect);
    let feedback_context =
        crate::facade::BridgeWritebackFeedbackContext::from_provenance(&feedback_provenance);

    let (loop_prevention, outcome, receipt) = runtime
        .execute_writeback_authority_with_feedback_context(
            &contract,
            &effect,
            &idempotence,
            Some(&feedback_context),
        )
        .expect("matching feedback should suppress before authority execution");

    assert_eq!(
        loop_prevention.disposition(),
        BridgeWritebackLoopDisposition::CanonicalNoop
    );
    assert_eq!(
        loop_prevention
            .incoming_feedback_context()
            .expect("matching feedback suppression must retain context")
            .provenance_digest(),
        feedback_context.provenance_digest()
    );
    assert_eq!(
        outcome,
        crate::facade::BridgeWritebackAuthorityOutcome::canonical_noop(&idempotence)
    );
    assert!(receipt.is_none());
}

#[test]
fn runtime_rejects_different_effect_same_causality_feedback_as_unsafe() {
    let runtime = runtime_with_writeback_authority(BridgeRuntimePolicy::default());
    let declaration = writeback_declaration(
        BridgeWritebackDeclarationIdentity::admit_bridge_owned("writeback:unsafe-feedback"),
        BridgeRequestKind::Authoritative,
        BridgeWritebackRequestMode::WritebackCapable,
        "unsafe-feedback",
    );
    let contract = runtime
        .admit_writeback_declaration(declaration)
        .expect("writeback declaration should admit");
    let causality = causality_basis(
        BridgeWritebackCausalityIdentity::admit_bridge_owned("causality:unsafe-feedback"),
        "commit-a",
    );
    let effect = runtime.lower_writeback_effect(
        &contract,
        &causality,
        BridgeWritebackEffectIdentity::admit_bridge_owned("effect:unsafe-feedback"),
        writeback_effect_intent(
            BridgeWritebackEffectClass::ProjectedStateDiff,
            "unsafe-feedback",
        ),
    );
    let idempotence = runtime.classify_writeback_idempotence(
        &effect,
        &contract,
        &truth_state_basis(&effect),
        BridgeWritebackIdempotenceIdentity::admit_bridge_owned("idempotence:unsafe-feedback"),
        BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression,
    );
    let changed_effect = runtime.lower_writeback_effect(
        &contract,
        &causality,
        BridgeWritebackEffectIdentity::admit_bridge_owned("effect:unsafe-feedback:changed"),
        writeback_effect_intent(
            BridgeWritebackEffectClass::ProjectedStateDiff,
            "unsafe-feedback:changed",
        ),
    );
    let changed_feedback_provenance = runtime.derive_writeback_feedback_provenance(&changed_effect);
    let changed_feedback_context = crate::facade::BridgeWritebackFeedbackContext::from_provenance(
        &changed_feedback_provenance,
    );

    let error = runtime
        .execute_writeback_authority_with_feedback_context(
            &contract,
            &effect,
            &idempotence,
            Some(&changed_feedback_context),
        )
        .expect_err("different-effect same-causality feedback must fail closed");

    assert_eq!(error.kind(), BridgeWritebackErrorKind::InvariantRejected);
}

#[test]
fn runtime_rejects_matching_feedback_when_repeated_authority_attempts_are_required() {
    let runtime = runtime_with_writeback_authority(BridgeRuntimePolicy::default());
    let declaration = writeback_declaration(
        BridgeWritebackDeclarationIdentity::admit_bridge_owned("writeback:contradictory-feedback"),
        BridgeRequestKind::Authoritative,
        BridgeWritebackRequestMode::WritebackCapable,
        "contradictory-feedback",
    );
    let contract = runtime
        .admit_writeback_declaration(declaration)
        .expect("writeback declaration should admit");
    let causality = causality_basis(
        BridgeWritebackCausalityIdentity::admit_bridge_owned("causality:contradictory-feedback"),
        "commit-a",
    );
    let effect = runtime.lower_writeback_effect(
        &contract,
        &causality,
        BridgeWritebackEffectIdentity::admit_bridge_owned("effect:contradictory-feedback"),
        writeback_effect_intent(
            BridgeWritebackEffectClass::ProjectedStateDiff,
            "contradictory-feedback",
        ),
    );
    let idempotence = runtime.classify_writeback_idempotence(
        &effect,
        &contract,
        &truth_state_basis(&effect),
        BridgeWritebackIdempotenceIdentity::admit_bridge_owned(
            "idempotence:contradictory-feedback",
        ),
        BridgeWritebackIdempotenceClass::AllowRepeatedAuthorityAttempt,
    );
    let feedback_provenance = runtime.derive_writeback_feedback_provenance(&effect);
    let feedback_context =
        crate::facade::BridgeWritebackFeedbackContext::from_provenance(&feedback_provenance);

    let error = runtime
        .execute_writeback_authority_with_feedback_context(
            &contract,
            &effect,
            &idempotence,
            Some(&feedback_context),
        )
        .expect_err("matching feedback with repeated-attempt idempotence must fail closed");

    assert_eq!(error.kind(), BridgeWritebackErrorKind::InvariantRejected);

    use crate::facade::{BridgeCommittedWritebackOrigin, BridgeWritebackLoopPreventionReport};
    use worth_relational::facade::{
        history::{BranchId, CommitId},
        publication::PatchStreamPosition,
    };
    let branch = BranchId("main".into());
    let commit = CommitId(2);
    let position = PatchStreamPosition(2);
    let key = "conditional:contradictory-feedback";
    runtime.record_committed_writeback_origin(BridgeCommittedWritebackOrigin {
        branch: branch.clone(),
        commit,
        position,
        effect_digest: effect.effect_intent_digest().into(),
        writeback_key: "writeback:contradictory-feedback".into(),
        conditional_key: Some(key.into()),
    });
    let native = runtime.correlate_committed_writeback(
        &(branch, commit, position),
        key,
        effect.effect_intent_digest(),
    );
    let report = BridgeWritebackLoopPreventionReport::classify_with_native(
        &effect,
        &idempotence,
        None,
        native,
    );
    assert_eq!(
        report.disposition(),
        BridgeWritebackLoopDisposition::RejectAsUnsafeFeedback
    );
}
