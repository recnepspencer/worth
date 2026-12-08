//! Metered, resumable evaluation: slicing never changes the outcome, the
//! recorded reads or the bill, and ceilings refuse deterministically.

use proptest::prelude::*;
use worth_expr::{
    Error, ExpressionDraft, ExpressionEvaluation, ExpressionInputs, ExpressionProfile,
    ExpressionSchema, ExpressionStep, ExpressionType, ExpressionValue, Resource,
};

use super::fixtures::{admit, admit_in, empty_catalog, inputs, schema, stepped};

const LOGICAL: [Resource; 6] = [
    Resource::SemanticWork,
    Resource::VisitedElements,
    Resource::InputBytes,
    Resource::OutputBytes,
    Resource::ScratchBytes,
    Resource::RetainedConsumptionBytes,
];

/// Everything an evaluation reports except how many slices it took.
fn observed(evaluation: ExpressionEvaluation) -> impl PartialEq + std::fmt::Debug {
    let cost = LOGICAL.map(|resource| evaluation.cost().used(resource));
    let consumption = evaluation.consumption().clone();
    (evaluation.into_result(), consumption, cost)
}

fn integer_schema() -> ExpressionSchema {
    ExpressionSchema::builder()
        .operand("a", ExpressionType::INT64)
        .and_then(|builder| builder.operand("b", ExpressionType::INT64))
        .and_then(|builder| builder.operand("xs", ExpressionType::list(ExpressionType::INT64)))
        .expect("fixture operands are valid")
        .build()
}

fn integer_inputs(a: i64, b: i64, xs: &[i64]) -> ExpressionInputs {
    let list = ExpressionValue::list(
        xs.iter()
            .map(|x| ExpressionValue::integer(i128::from(*x)))
            .collect(),
    );
    ExpressionInputs::builder(&integer_schema())
        .bind("a", ExpressionValue::integer(i128::from(a)))
        .and_then(|builder| builder.bind("b", ExpressionValue::integer(i128::from(b))))
        .and_then(|builder| builder.bind("xs", list))
        .expect("fixture inputs conform")
        .build()
}

/// Integer programs over `a`, `b` and `xs` that may overflow, divide by
/// zero, short-circuit and iterate.
fn program() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        Just("a".to_string()),
        Just("b".to_string()),
        (-9_i64..10).prop_map(|value| format!("({value})")),
        Just("length(xs)".to_string()),
        Just("sum(xs)".to_string()),
        Just("sum(xs.map(x, x * a - b))".to_string()),
        Just("length(xs.filter(x, x > b))".to_string()),
    ];
    leaf.prop_recursive(5, 40, 3, |inner| {
        prop_oneof![
            (
                inner.clone(),
                prop_oneof![Just("+"), Just("-"), Just("*"), Just("/"), Just("%")],
                inner.clone()
            )
                .prop_map(|(left, op, right)| format!("({left} {op} {right})")),
            (inner.clone(), inner.clone(), inner.clone()).prop_map(
                |(test, then, otherwise)| format!("({test} < {then} ? {then} : {otherwise})")
            ),
            (inner.clone(), inner.clone()).prop_map(|(left, right)| format!(
                "([{left}, {right}].any(y, y == b) ? {left} : {right})"
            )),
            (inner.clone(), inner).prop_map(|(left, right)| format!("max({left}, {right})")),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn sliced_runs_resume_to_the_unsliced_outcome_bill_and_reads(
        source in program(),
        a in any::<i64>(),
        b in -4_i64..5,
        xs in proptest::collection::vec(-1_000_i64..1_000, 0..12),
        quantum in 0_u64..6,
    ) {
        let admitted = admit_in(&integer_schema(), &source).expect("generated programs admit");
        let bound = integer_inputs(a, b, &xs);
        let whole = admitted.compile().evaluate(&bound, &ExpressionProfile::interactive());
        let work = whole.cost().used(Resource::SemanticWork);
        let (sliced, suspensions) = stepped(&admitted, &bound, quantum);
        if work <= quantum.max(1) {
            prop_assert_eq!(suspensions, 0);
        }
        prop_assert_eq!(observed(sliced), observed(whole));
    }
}

#[test]
fn a_suspended_continuation_reports_its_bill_so_far() {
    let admitted = admit("members.map(m, m.thickness * 2.0)").expect("admits");
    let mut continuation = admitted
        .compile()
        .start(&inputs(), &ExpressionProfile::interactive())
        .expect("inputs bind");
    let mut previous = 0;
    loop {
        match continuation.step(0) {
            ExpressionStep::Suspended(next) => {
                let spent = next.cost().used(Resource::SemanticWork);
                assert!(spent > previous, "a zero quantum still makes progress");
                previous = spent;
                continuation = next;
            }
            ExpressionStep::Complete(evaluation) => {
                assert!(evaluation.cost().slices() > 1);
                assert!(evaluation.into_result().is_ok());
                break;
            }
        }
    }
}

#[test]
fn exhausting_the_work_ceiling_refuses_identically_under_any_slicing() {
    let admitted =
        admit("[1, 2, 3, 4, 5, 6, 7, 8].map(x, x * count).filter(x, x > 10)").expect("admits");
    let compiled = admitted.compile();
    let whole = compiled.evaluate(&inputs(), &ExpressionProfile::interactive());
    let needed = whole.cost().used(Resource::SemanticWork);
    let tight = ExpressionProfile::interactive()
        .narrowed(Resource::SemanticWork, needed - 1)
        .expect("narrows");
    let refused = compiled.evaluate(&inputs(), &tight);
    assert!(matches!(
        refused.result(),
        Err(Error::ResourceExceeded { resource: Resource::SemanticWork, limit, .. }) if *limit == needed - 1
    ));
    let mut continuation = compiled.start(&inputs(), &tight).expect("inputs bind");
    let sliced = loop {
        match continuation.step(1) {
            ExpressionStep::Complete(evaluation) => break evaluation,
            ExpressionStep::Suspended(next) => continuation = next,
        }
    };
    assert_eq!(observed(sliced), observed(refused));
    let exact = ExpressionProfile::interactive()
        .narrowed(Resource::SemanticWork, needed)
        .expect("narrows");
    assert_eq!(
        observed(compiled.evaluate(&inputs(), &exact)),
        observed(whole)
    );
}

#[test]
fn a_supplied_profile_narrows_but_never_widens_the_admitted_one() {
    let source = "[1, 2, 3, 4].map(x, x * 2)";
    let narrow = ExpressionProfile::interactive()
        .narrowed(Resource::SemanticWork, 3)
        .expect("narrows");
    let schema = schema();
    let admitted = ExpressionDraft::parse(source)
        .and_then(|draft| draft.admit(&schema, &empty_catalog(&schema), narrow))
        .expect("admits");
    let widened = admitted
        .compile()
        .evaluate(&inputs(), &ExpressionProfile::engineering());
    assert!(matches!(
        widened.result(),
        Err(Error::ResourceExceeded { limit: 3, .. })
    ));
}
