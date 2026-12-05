use super::super::{add, Studio3D};
use super::*;
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::{
    facade::{
        primary_graph::{
            CustomInvariantFailurePhase, InvariantViolationFields,
            WorthQueryApplicationUncommitted, WorthQueryOperationBodyDenial,
        },
        WorthQuerySessionRunDenial,
    },
    Session,
};
use worth_relational::facade::runtime::CustomInvariantFailureCause;

fn studio() -> Studio3D {
    Studio3D::new(vec![
        (1, [0.0; 3], [1.0; 3]),
        (10, [25.0; 3], [26.0; 3]),
        (OTHER_EDGE, [0.0; 3], [1.0; 3]),
    ])
}

fn realization(body_kind: Option<&str>) -> SetRealization {
    SetRealization {
        name: REALIZATION.into(),
        body_kind: body_kind.map(str::to_owned),
    }
}

struct Observe;
impl Observe {
    fn case(case: Case) -> Self {
        OBSERVED.with_borrow_mut(|observed| observed.case = Some(case));
        Self
    }
}
impl Drop for Observe {
    fn drop(&mut self) {
        OBSERVED.with_borrow_mut(|observed| *observed = Observed::default());
    }
}

#[test]
fn clearing_non_indexed_metadata_refuses_without_advancing_the_head() {
    let studio = studio();
    let session = studio.session();
    let revision = revision(&session);
    let result = session.run(realization(None));
    let Err(WorthQuerySessionRunDenial::Uncommitted(uncommitted)) = result else {
        panic!("expected realization integrity to refuse: {result:?}");
    };
    let WorthQueryApplicationUncommitted::Denied(denial) = *uncommitted else {
        panic!("expected realization integrity to refuse: {uncommitted:?}");
    };
    let failure = denial.custom_invariant_denial();
    assert!(
        matches!(failure, Some(InvariantViolationFields::CustomInvariantViolation { identity, .. })
            if identity.rule_id.as_str() == RealizationIntegrity::IDENTIFIER),
        "{failure:?}"
    );
    assert_eq!(revision, self::revision(&session));
    assert_eq!(studio.state.take_maintained(), 0);
}

#[test]
fn preparation_and_evaluation_read_each_selected_model_and_its_unchanged_neighbors() {
    let studio = studio();
    let session = studio.session();
    let _observe = Observe::case(Case::Read);
    session.run(realization(Some("sheet"))).unwrap();
    let mut reads = OBSERVED.with_borrow_mut(|o| std::mem::take(&mut o.evaluated));
    reads.sort_unstable();
    assert_eq!(
        reads,
        [
            (MODEL.into(), vec![1], vec![1]),
            (OTHER_MODEL.into(), vec![OTHER_EDGE], vec![OTHER_EDGE]),
        ]
    );
    assert_eq!(studio.state.take_maintained(), 0);

    let other = AddEdge {
        model: OTHER_MODEL.into(),
        ..add(202, [0.5; 3], [1.5; 3], None)
    };
    let outcome = session
        .batch()
        .ordered()
        .run(1, |draft| {
            draft.push_stage::<ApplicationNoOutputGraph, _>(add(2, [0.5; 3], [1.5; 3], None));
            draft.push_stage::<ApplicationNoOutputGraph, _>(other);
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap()
        .unwrap();
    assert!(matches!(
        outcome,
        worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome::Committed(_)
    ));
    let (mut reads, count) =
        OBSERVED.with_borrow_mut(|o| (std::mem::take(&mut o.evaluated), o.evaluation_count));
    assert_eq!(count, 2);
    for (_, _, after) in &mut reads {
        after.sort_unstable();
    }
    reads.sort_unstable();
    assert_eq!(
        reads,
        [
            (MODEL.into(), vec![1], vec![1, 2]),
            (OTHER_MODEL.into(), vec![OTHER_EDGE], vec![OTHER_EDGE, 202]),
        ]
    );
}

#[test]
fn another_rules_index_is_refused_in_both_phases() {
    let studio = studio();
    let session = studio.session();
    for (case, phase) in [
        (
            Case::UndeclaredDuringPreparation,
            CustomInvariantFailurePhase::Preparation,
        ),
        (
            Case::UndeclaredDuringEvaluation,
            CustomInvariantFailurePhase::Execution,
        ),
    ] {
        let _observe = Observe::case(case);
        assert_access_refused(
            &session,
            || session.run(add(2, [0.5; 3], [1.5; 3], None)),
            phase,
            WorthQueryInvariantAccessDenialKind::OutsideDeclaredAccess,
        );
    }
}

#[test]
fn an_undeclared_source_entity_kind_refuses_before_querying() {
    let _reset = Observe;
    OBSERVED.with_borrow_mut(|observed| observed.omit_source_kind = true);
    let studio = studio();
    let _observe = Observe::case(Case::Read);
    let session = studio.session();
    assert_access_refused(
        &session,
        || session.run(realization(Some("sheet"))),
        CustomInvariantFailurePhase::Preparation,
        WorthQueryInvariantAccessDenialKind::OutsideDeclaredAccess,
    );
}

#[test]
fn an_ordinary_invariant_refuses_a_model_observed_only_by_another_rule() {
    let studio = studio();
    let _observe = Observe::case(Case::UnpreparedScope);
    let session = studio.session();
    assert_access_refused(
        &session,
        || session.run(add(2, [0.5; 3], [1.5; 3], None)),
        CustomInvariantFailurePhase::Preparation,
        WorthQueryInvariantAccessDenialKind::OutsidePreparedScope,
    );
}

#[test]
fn an_ordinary_invariant_cannot_admit_an_extra_index_hit_during_evaluation() {
    let studio = studio();
    let _observe = Observe::case(Case::UnpreparedHit);
    let session = studio.session();
    assert_access_refused(
        &session,
        || session.run(add(2, [0.5; 3], [1.5; 3], None)),
        CustomInvariantFailurePhase::Execution,
        WorthQueryInvariantAccessDenialKind::OutsidePreparedScope,
    );
}

fn assert_access_refused<R>(
    session: &Session<'_, super::super::SpatialProgram>,
    action: impl FnOnce() -> Result<R, WorthQuerySessionRunDenial<WorthQueryOperationBodyDenial>>,
    expected_phase: CustomInvariantFailurePhase,
    expected_kind: WorthQueryInvariantAccessDenialKind,
) {
    let before = revision(session);
    let result = action();
    let Err(WorthQuerySessionRunDenial::Uncommitted(uncommitted)) = result else {
        panic!("expected invariant access refusal");
    };
    let WorthQueryApplicationUncommitted::Denied(denial) = *uncommitted else {
        panic!("expected invariant access refusal");
    };
    assert!(
        matches!(
            denial.custom_invariant_denial(),
            Some(InvariantViolationFields::CustomInvariantFailure { cause: Some(cause), phase, .. })
                if *phase == expected_phase
                    && matches!(cause.as_ref(), CustomInvariantFailureCause::Access(access) if access.kind() == expected_kind)
        ),
        "{denial:?}"
    );
    assert_eq!(before, revision(session));
}

fn revision(session: &Session<'_, super::super::SpatialProgram>) -> u64 {
    session
        .branches()
        .observe(session.branch())
        .unwrap()
        .revision()
        .get()
}
