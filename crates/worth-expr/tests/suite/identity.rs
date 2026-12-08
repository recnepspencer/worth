//! Program identity: equal meaning has one SHA-256 identity whatever its
//! spelling, distinct meaning has distinct identity, and evaluation is a
//! pure function of program and inputs.

use worth_expr::{ExpressionDraft, ExpressionFunctionCatalog, ExpressionProfile, ExpressionType};

use super::fixtures::{admit, evaluate, function, schema};

fn identity(source: &str) -> worth_expr::ExpressionProgramIdentity {
    *admit(source)
        .unwrap_or_else(|error| panic!("{source}: {error:?}"))
        .identity()
}

#[test]
fn spelling_and_re_admission_do_not_change_identity() {
    assert_eq!(identity("width+1.0"), identity("width + 1.00"));
    assert_eq!(
        identity("(width) * (2.0)"),
        identity("width * 2.0 // twice")
    );
    assert_eq!(
        identity("let t = width; t + t"),
        identity("let u = width; u + u")
    );
    assert_eq!(
        identity("Frame { thickness: clear_width, material: Material::Steel }"),
        identity("Frame { material: Material::Steel, thickness: clear_width }")
    );
    let schema = schema();
    let draft = ExpressionDraft::parse("width * depth").expect("parses");
    let catalog =
        ExpressionFunctionCatalog::builder(&schema, ExpressionProfile::interactive()).build();
    let interactive = draft
        .admit(&schema, &catalog, ExpressionProfile::interactive())
        .expect("admits");
    let engineering = draft
        .admit(&schema, &catalog, ExpressionProfile::engineering())
        .expect("admits");
    assert_eq!(interactive.identity(), engineering.identity());
    assert_eq!(interactive.compile().identity(), interactive.identity());
}

#[test]
fn any_change_of_meaning_changes_identity() {
    let distinct = [
        "width + 1.0",
        "width + 2.0",
        "width - 1.0",
        "depth + 1.0",
        "1.0 + width",
        "width < depth",
        "width <= depth",
        r#"decimal("1.5") == price"#,
        r#"decimal("1.50001") == price"#,
        "contains(\"a\", \"b\")",
        "contains_ignore_ascii_case(\"a\", \"b\")",
        "due == due",
    ];
    let identities: Vec<_> = distinct.iter().map(|source| identity(source)).collect();
    for (index, first) in identities.iter().enumerate() {
        for (offset, second) in identities[index + 1..].iter().enumerate() {
            assert_ne!(
                first,
                second,
                "{} vs {}",
                distinct[index],
                distinct[index + 1 + offset]
            );
        }
    }
}

#[test]
fn function_identity_excludes_parameter_names_but_includes_bodies() {
    let schema = schema();
    let install = |declaration| {
        let mut builder =
            ExpressionFunctionCatalog::builder(&schema, ExpressionProfile::interactive());
        builder.install(declaration).expect("installs");
        *builder
            .build()
            .functions()
            .next()
            .expect("installed")
            .identity()
    };
    let float = [("w", ExpressionType::Float64)];
    let renamed = [("v", ExpressionType::Float64)];
    let doubled = install(function(
        "geometry::scale",
        &float,
        ExpressionType::Float64,
        "w * 2.0",
    ));
    assert_eq!(
        doubled,
        install(function(
            "geometry::scale",
            &renamed,
            ExpressionType::Float64,
            "v * 2.0"
        ))
    );
    assert_ne!(
        doubled,
        install(function(
            "geometry::scale",
            &float,
            ExpressionType::Float64,
            "w * 3.0"
        ))
    );
}

#[test]
fn identity_renders_as_its_sha256_digest() {
    let id = identity("width * 2.0");
    let rendered = id.to_string();
    assert_eq!(rendered.len(), 64);
    let hex: String = id
        .digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(rendered, hex);
}

#[test]
fn evaluation_is_a_pure_function_of_program_and_inputs() {
    let source = "members.map(m, magnitude(m.thickness, mm) * width / 3.0)";
    let first = evaluate(source);
    let second = evaluate(source);
    let bits = |evaluation: &worth_expr::ExpressionEvaluation| -> Vec<u64> {
        evaluation
            .result()
            .expect("evaluates")
            .items()
            .expect("a list")
            .iter()
            .map(|item| item.as_f64().expect("Float64").to_bits())
            .collect()
    };
    assert_eq!(bits(&first), bits(&second));
    assert_eq!(
        bits(&first),
        [0.01_f64, 0.02, 0.03]
            .map(|m| (m * 1000.0) * 2.5 / 3.0)
            .map(f64::to_bits)
    );
    assert_eq!(first.consumption(), second.consumption());
    assert_eq!(first.cost(), second.cost());
    assert_eq!(first.identity(), second.identity());
}
