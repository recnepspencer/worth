//! Original application values cross installation and commit without text matching.
use super::*;
use rule::{Refusal, RefusalBinding};

fn assert_installation_cause(denial: &WorthQueryApplicationPreparationDenial, expected: &Refusal) {
    let WorthQueryApplicationPreparationDenial::Publication(denial) = denial else {
        panic!("wrong seed publication phase: {denial:?}")
    };
    assert_cause(
        denial
            .custom_invariant_denial()
            .expect("original installed invariant cause"),
        expected,
    );
    assert_eq!(
        denial.decode_invariant_refusal::<RefusalBinding>().unwrap(),
        *expected
    );
}

fn assert_cause(denial: &InvariantViolationFields, expected: &Refusal) {
    match (denial, expected) {
        (
            InvariantViolationFields::CustomInvariantViolation { identity, .. },
            Refusal::Membership { .. },
        ) => assert_eq!(identity.rule_id.as_str(), rule::OneOf::IDENTIFIER),
        (
            InvariantViolationFields::CustomInvariantFailure {
                identity,
                phase,
                failure,
                ..
            },
            Refusal::Capacity { .. },
        ) => {
            assert_eq!(
                identity.semantic_identity().rule_id.as_str(),
                rule::OneOf::IDENTIFIER
            );
            assert_eq!(*phase, CustomInvariantFailurePhase::Execution);
            assert_eq!(*failure, ResultCustomInvariantFailureKind::ExecutionError);
        }
        _ => panic!("wrong typed outcome: {denial:?}"),
    }
}
#[test]
fn installation_refuses_missing_required_case_and_preserves_custom_capacity_cause() {
    let Err(WorthQueryApplicationPreparationDenial::Publication(missing)) =
        world::try_install_seed(None, None)
    else {
        panic!("missing required case must fail publication");
    };
    let fields = missing
        .native_commit_denial()
        .and_then(|error| error.invariant_violation_fields());
    let Some(InvariantViolationFields::EntityAspectExclusion {
        entity_id,
        kind_id,
        group_id,
        required: true,
        active_count: 0,
    }) = fields
    else {
        panic!("expected the original Native exclusion: {missing:?}");
    };
    assert_eq!(entity_id.partition_value(), 0);
    assert_ne!(kind_id.as_u32(), 0);
    let declaration = Schema::declaration().unwrap();
    let (_, contract, _, _) = declaration
        .member_provenance()
        .fragment_catalog()
        .exclusive_groups()
        .find(|(entity, _, required, _)| *entity == Record::reference().name() && *required)
        .unwrap();
    assert_eq!(
        *group_id,
        worth_foundational_identities::facade::CanonicalDigestId::new(*contract).render_hex()
    );
    let denial = match world::try_install_seed(None, Some(256)) {
        Err(denial) => denial,
        Ok(_) => panic!("custom capacity rule must refuse the seed"),
    };
    assert_installation_cause(&denial, &capacity_refusal());
    let host = world::try_install_seed(None, Some(255)).unwrap();
    assert_eq!(world::read(&host).first, Some(255));
}

#[test]
fn commit_retains_custom_capacity_failure_cause() {
    let host = world::install();
    let outcome = world::edit(&host, authoring::Change::OverCapacity, "cause-failure");
    let WorthQueryApplicationMutationOutcome::Commit(WorthQueryApplicationUncommitted::Denied(
        denial,
    )) = outcome
    else {
        panic!("must refuse at publication: {outcome:?}");
    };
    let expected = capacity_refusal();
    assert_cause(denial.custom_invariant_denial().unwrap(), &expected);
    assert_eq!(
        denial.decode_invariant_refusal::<RefusalBinding>().unwrap(),
        expected
    );
    assert_eq!(world::read(&host).first, Some(11));
}

fn capacity_refusal() -> Refusal {
    Refusal::Capacity {
        field: "Record.First.FirstValue".into(),
        maximum: 255,
        observed: 256,
    }
}
