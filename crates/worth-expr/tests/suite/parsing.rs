//! Grammar, literal forms, typing refusals and their source spans, and the
//! structural ceilings parsing and admission enforce.

use worth_expr::{
    Error, ExpressionDraft, ExpressionProfile, ExpressionType, IntegerType, Occurrence, Resource,
};

use super::fixtures::{
    admit, admitted_type, empty_catalog, int, length, nominal, refusal, schema, value,
};

fn syntax_refusal(source: &str) -> (String, (u32, u32)) {
    match ExpressionDraft::parse(source) {
        Err(Error::Syntax {
            reason,
            at: Some(Occurrence::Source(span)),
        }) => (reason, (span.start(), span.end())),
        other => panic!("{source}: expected a located syntax error, found {other:?}"),
    }
}

fn exceeded(error: &Error) -> Resource {
    match error {
        Error::ResourceExceeded { resource, .. } => *resource,
        other => panic!("expected a resource refusal, found {other:?}"),
    }
}

fn narrowed(resource: Resource, limit: u64) -> ExpressionProfile {
    ExpressionProfile::interactive()
        .narrowed(resource, limit)
        .expect("fixture ceilings narrow")
}

#[test]
fn syntax_errors_name_the_offending_token_span() {
    assert_eq!(syntax_refusal("width + * 2.0").1, (8, 9));
    assert_eq!(syntax_refusal("width $ depth").1, (6, 7));
    let (reason, _) = syntax_refusal("width < depth < width");
    assert!(reason.contains("chained comparison"), "{reason}");
    let (reason, _) = syntax_refusal("ready == ready == ready");
    assert!(reason.contains("chained equality"), "{reason}");
    assert!(syntax_refusal(r#""open"#).0.contains("unterminated"));
    assert!(syntax_refusal(r#""\q""#).0.contains("escape"));
    for source in ["width ** 2.0", "width ^ 2.0", "width;", "a.b.", "f(,)", ""] {
        assert!(
            matches!(ExpressionDraft::parse(source), Err(Error::Syntax { .. })),
            "{source}"
        );
    }
}

#[test]
fn type_errors_carry_the_span_of_the_offending_clause() {
    let error = refusal("count + width * 2.0");
    assert!(matches!(error, Error::TypeMismatch { .. }), "{error:?}");
    let span = error.span().expect("parsed source maps to spans");
    assert!(span.start() < span.end() && span.end() <= 19, "{span:?}");
    let message = error.to_string();
    assert!(
        message.contains("Int64") && message.contains("Float64"),
        "{message}"
    );
    assert!(
        matches!(refusal("missing_operand"), Error::UnknownBinding { name, .. } if name == "missing_operand")
    );
    assert!(matches!(
        refusal("frame.weight"),
        Error::UnknownBinding { .. }
    ));
    assert!(matches!(
        refusal("ready ? 1.0 : \"no\""),
        Error::TypeMismatch { .. }
    ));
    assert!(matches!(
        refusal("clear_width + quantity(1.0, s)"),
        Error::TypeMismatch { .. }
    ));
    assert!(matches!(
        refusal("quantity(1.0, parsec)"),
        Error::UnknownBinding { .. }
    ));
    assert!(matches!(
        refusal("[1.0, \"two\"]"),
        Error::TypeMismatch { .. }
    ));
}

#[test]
fn precedence_and_literal_forms_follow_the_grammar() {
    assert_eq!(value("1 + 2 * 3"), int(7));
    assert_eq!(value("(1 + 2) * 3"), int(9));
    assert_eq!(value("-2 * 3 + 1"), int(-5));
    assert_eq!(value("0x7f + count"), int(134));
    assert_eq!(admitted_type("1.5e3 + width"), ExpressionType::Float64);
    assert_eq!(
        admitted_type("label ?? label ?? \"x\""),
        ExpressionType::String
    );
    assert_eq!(
        admitted_type("ready ? label ?? \"a\" : \"b\""),
        ExpressionType::String
    );
    assert_eq!(
        admitted_type("width // a comment\n + 1.0"),
        ExpressionType::Float64
    );
    assert_eq!(
        admitted_type("int64(-9223372036854775808)"),
        ExpressionType::Integer(IntegerType::Int64)
    );
    assert_eq!(admitted_type(r#"bytes("00ff")"#), ExpressionType::Bytes);
    assert_eq!(
        admitted_type(r#"logic4("01XZ")"#),
        ExpressionType::Logic4(4)
    );
    assert_eq!(
        admitted_type("none<Float64> ?? width"),
        ExpressionType::Float64
    );
    let record = "Frame { thickness: quantity(1.0, mm), material: Material::Steel }";
    assert_eq!(
        admitted_type(record),
        ExpressionType::Record(nominal("Frame"))
    );
    assert_eq!(admitted_type(&format!("({record}).thickness")), length());
    assert!(matches!(
        refusal("Frame { thickness: quantity(1.0, mm) }"),
        Error::MissingOperand { .. }
    ));
    assert!(matches!(refusal("int8(128)"), Error::InvalidValue { .. }));
}

#[test]
fn expected_result_types_are_enforced_at_admission() {
    let schema = schema();
    let catalog = empty_catalog(&schema);
    let draft = ExpressionDraft::parse("width * 2.0").expect("parses");
    let admit_as = |expected: &ExpressionType| {
        draft.admit_as(
            &schema,
            &catalog,
            ExpressionProfile::interactive(),
            expected,
        )
    };
    assert!(admit_as(&ExpressionType::Float64).is_ok());
    assert!(matches!(
        admit_as(&ExpressionType::Bool),
        Err(Error::TypeMismatch { .. })
    ));
    let undeclared = ExpressionType::Record(nominal("Door"));
    assert!(matches!(
        admit_as(&undeclared),
        Err(Error::UnknownBinding { .. })
    ));
}

#[test]
fn parsing_and_admission_are_bounded_by_their_profiles() {
    let long = "width + ".repeat(20) + "width";
    let bounded = |resource, limit| {
        ExpressionDraft::parse_within(&long, &narrowed(resource, limit)).unwrap_err()
    };
    assert_eq!(
        exceeded(&bounded(Resource::SourceBytes, 16)),
        Resource::SourceBytes
    );
    assert_eq!(
        exceeded(&bounded(Resource::SyntaxNodes, 8)),
        Resource::SyntaxNodes
    );
    let deep = "(".repeat(200) + "width" + &")".repeat(200);
    assert_eq!(
        exceeded(&ExpressionDraft::parse(&deep).unwrap_err()),
        Resource::SyntaxDepth
    );
    let nested = "-".repeat(10_000) + "1.0";
    assert_eq!(
        exceeded(&ExpressionDraft::parse(&nested).unwrap_err()),
        Resource::SyntaxDepth
    );

    // A draft read under wide ceilings is re-checked against the admitting profile.
    let schema = schema();
    let catalog = empty_catalog(&schema);
    let draft = ExpressionDraft::parse(&long).expect("parses under engineering ceilings");
    let refused = draft.admit(&schema, &catalog, narrowed(Resource::SyntaxNodes, 8));
    assert_eq!(exceeded(&refused.unwrap_err()), Resource::SyntaxNodes);
    assert!(draft
        .admit(&schema, &catalog, ExpressionProfile::interactive())
        .is_ok());
}

#[test]
fn profiles_narrow_but_never_widen() {
    let interactive = ExpressionProfile::interactive();
    for (resource, limit) in interactive.limits() {
        assert!(
            limit <= ExpressionProfile::engineering().limit(resource),
            "{resource:?}"
        );
        assert!(interactive.narrowed(resource, limit + 1).is_err());
        assert!(interactive.narrowed(resource, 0).is_err());
    }
}

#[test]
fn admitted_source_maps_locate_every_node() {
    let admitted = admit("width * 2.0").expect("admits");
    let map = admitted.source_map();
    assert!(!map.is_empty());
    assert!(
        (0..map.len()).all(|index| map.origin(index).and_then(|origin| origin.span()).is_some())
    );
}
