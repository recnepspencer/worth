//! Metered evaluation: every step is charged before it runs, so a ceiling one
//! unit short of the bill refuses at exactly that ceiling and a ceiling equal
//! to the bill reproduces the unbounded outcome.

use proptest::prelude::*;
use worth_expr::{
    Error, ExpressionDraft, ExpressionEvaluation, ExpressionInputs, ExpressionProfile,
    ExpressionSchema, ExpressionType, ExpressionValue, Resource,
};

use super::fixtures::{admit, admit_in, empty_catalog, inputs, schema};

const LOGICAL: [Resource; 6] = [
    Resource::SemanticWork,
    Resource::VisitedElements,
    Resource::InputBytes,
    Resource::OutputBytes,
    Resource::ScratchBytes,
    Resource::RetainedConsumptionBytes,
];

/// Everything an evaluation reports: outcome, reads and logical bill.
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

/// The evaluation of `admitted` under a semantic-work ceiling of `limit`.
fn under_work_ceiling(
    admitted: &worth_expr::AdmittedExpression,
    inputs: &ExpressionInputs,
    limit: u64,
) -> ExpressionEvaluation {
    let ceiling = ExpressionProfile::interactive()
        .narrowed(Resource::SemanticWork, limit)
        .expect("narrows");
    admitted.compile().evaluate(inputs, &ceiling)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn a_work_ceiling_refuses_exactly_one_unit_short_of_the_bill(
        source in program(),
        a in any::<i64>(),
        b in -4_i64..5,
        xs in proptest::collection::vec(-1_000_i64..1_000, 0..12),
    ) {
        let admitted = admit_in(&integer_schema(), &source).expect("generated programs admit");
        let bound = integer_inputs(a, b, &xs);
        let whole = admitted.compile().evaluate(&bound, &ExpressionProfile::interactive());
        let work = whole.cost().used(Resource::SemanticWork);
        prop_assert!(work > 0, "every evaluation visits its root");
        // Profiles admit only nonzero ceilings.
        if work > 1 {
            let short = under_work_ceiling(&admitted, &bound, work - 1);
            let refused_at_ceiling = matches!(
                short.result(),
                Err(Error::ResourceExceeded { resource: Resource::SemanticWork, limit, .. })
                    if *limit == work - 1
            );
            prop_assert!(refused_at_ceiling, "{source}: {:?}", short.result());
            prop_assert!(short.cost().used(Resource::SemanticWork) < work);
        }
        let exact = under_work_ceiling(&admitted, &bound, work);
        prop_assert_eq!(observed(exact), observed(whole));
    }
}

#[test]
fn exhausting_the_work_ceiling_refuses_before_the_unpaid_step() {
    let admitted =
        admit("[1, 2, 3, 4, 5, 6, 7, 8].map(x, x * count).filter(x, x > 10)").expect("admits");
    let whole = admitted
        .compile()
        .evaluate(&inputs(), &ExpressionProfile::interactive());
    let needed = whole.cost().used(Resource::SemanticWork);
    let refused = under_work_ceiling(&admitted, &inputs(), needed - 1);
    assert!(matches!(
        refused.result(),
        Err(Error::ResourceExceeded { resource: Resource::SemanticWork, limit, .. }) if *limit == needed - 1
    ));
    assert!(refused.cost().used(Resource::SemanticWork) < needed);
    assert_eq!(
        observed(under_work_ceiling(&admitted, &inputs(), needed)),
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

#[test]
fn repeated_integer_field_evaluations_keep_the_machine_bill_reads_and_denials() {
    use super::fixtures::{int, nominal};
    let schema = ExpressionSchema::builder()
        .record("Vendor", 1, [("price", ExpressionType::INT64)])
        .unwrap()
        .operand("parent", ExpressionType::Record(nominal("Vendor")))
        .unwrap()
        .operand("units", ExpressionType::INT64)
        .unwrap()
        .build();
    let admitted = admit_in(&schema, "units * parent.price").unwrap();
    let warm = admitted.compile();
    let full = ExpressionProfile::interactive();
    let narrow = full.narrowed(Resource::SemanticWork, 1).unwrap();
    for (units, price, profile) in [
        (Some(3), 2, &full),
        (Some(-2), 7, &full),
        (None, 3, &full),
        (Some(i128::from(i64::MAX)), 2, &full),
        (Some(7), 8, &narrow),
    ] {
        let mut builder = ExpressionInputs::builder(&schema)
            .bind("parent", ExpressionValue::record(vec![int(price)]))
            .unwrap();
        if let Some(units) = units {
            builder = builder.bind("units", int(units)).unwrap();
        }
        let inputs = builder.build();
        let fresh = admitted.compile().evaluate(&inputs, profile);
        assert_eq!(observed(warm.evaluate(&inputs, profile)), observed(fresh));
    }
}
