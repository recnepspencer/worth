//! Installed functions: exact signatures, closed bodies, acyclic closure,
//! and one evaluation budget shared with their callers.

use worth_expr::{
    Error, ExpressionDraft, ExpressionFunctionCatalog, ExpressionProfile, ExpressionType, Resource,
};

use super::fixtures::{float, function, inputs, schema};

fn catalog() -> ExpressionFunctionCatalog {
    let schema = schema();
    let mut builder = ExpressionFunctionCatalog::builder(&schema, ExpressionProfile::interactive());
    let float_pair = [
        ("w", ExpressionType::Float64),
        ("h", ExpressionType::Float64),
    ];
    builder
        .install(function(
            "geometry::area",
            &float_pair,
            ExpressionType::Float64,
            "w * h",
        ))
        .expect("area installs");
    builder
        .install(function(
            "geometry::double_area",
            &float_pair,
            ExpressionType::Float64,
            "geometry::area(w, h) * 2.0",
        ))
        .expect("callers install over earlier functions");
    builder.build()
}

#[test]
fn installed_functions_resolve_exact_signatures_and_evaluate() {
    let schema = schema();
    let catalog = catalog();
    let admitted = ExpressionDraft::parse("geometry::double_area(width, depth)")
        .and_then(|draft| draft.admit(&schema, &catalog, ExpressionProfile::interactive()))
        .expect("the call admits");
    assert_eq!(admitted.functions().len(), 1);
    let evaluation = admitted
        .compile()
        .evaluate(&inputs(), &ExpressionProfile::interactive());
    assert_eq!(evaluation.cost().calls(), 2);
    assert_eq!(evaluation.into_result(), Ok(float(2.5)));
    let refused = ExpressionDraft::parse("geometry::area(width, count)")
        .and_then(|draft| draft.admit(&schema, &catalog, ExpressionProfile::interactive()));
    assert!(matches!(refused, Err(Error::TypeMismatch { .. })));
}

#[test]
fn installation_refuses_ambiguous_mistyped_reserved_and_open_bodies() {
    let schema = schema();
    let mut builder = ExpressionFunctionCatalog::builder(&schema, ExpressionProfile::interactive());
    let area = function(
        "geometry::area",
        &[("w", ExpressionType::Float64)],
        ExpressionType::Float64,
        "w",
    );
    builder.install(area.clone()).expect("installs");
    assert!(matches!(
        builder.install(area),
        Err(Error::AmbiguousBinding { .. })
    ));
    let wrong_result = function("geometry::bad", &[], ExpressionType::Bool, "1.0");
    assert!(matches!(
        builder.install(wrong_result),
        Err(Error::TypeMismatch { .. })
    ));
    let reserved = function("sqrt", &[], ExpressionType::Float64, "1.0");
    assert!(matches!(
        builder.install(reserved),
        Err(Error::UnsupportedFeature { .. })
    ));
    let leaky = function(
        "geometry::leak",
        &[("w", ExpressionType::Float64)],
        ExpressionType::Float64,
        "w + depth",
    );
    assert!(matches!(
        builder.install(leaky),
        Err(Error::UnknownBinding { .. })
    ));
    let recursive = function(
        "geometry::loop",
        &[],
        ExpressionType::Float64,
        "geometry::loop()",
    );
    assert!(matches!(
        builder.install(recursive),
        Err(Error::UnknownBinding { .. })
    ));
    assert_eq!(builder.build().functions().len(), 1);
}

#[test]
fn calls_share_the_callers_work_ceiling() {
    let schema = schema();
    let catalog = catalog();
    let admitted = ExpressionDraft::parse("geometry::double_area(width, depth)")
        .and_then(|draft| draft.admit(&schema, &catalog, ExpressionProfile::interactive()))
        .expect("admits");
    let compiled = admitted.compile();
    let needed = compiled
        .evaluate(&inputs(), &ExpressionProfile::interactive())
        .cost()
        .used(Resource::SemanticWork);
    let tight = ExpressionProfile::interactive()
        .narrowed(Resource::SemanticWork, needed - 1)
        .expect("narrows");
    let refused = compiled.evaluate(&inputs(), &tight).into_result();
    assert!(matches!(
        refused,
        Err(Error::ResourceExceeded {
            resource: Resource::SemanticWork,
            ..
        })
    ));
}
