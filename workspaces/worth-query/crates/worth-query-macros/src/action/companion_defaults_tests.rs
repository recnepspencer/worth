//! Companion naming at the action derive boundary.
use super::expand;

fn expansion(extra: &str) -> syn::Result<String> {
    let input = syn::parse_str(&format!(
        "#[worth_query(schema = S, context = C, namespace = NS, scope = Row::COL.id,
            scope_const = 1, decision = Decision, principal_only, access(), {extra})]
         struct Foo;"
    ))?;
    expand(&input).map(|tokens| tokens.to_string())
}

#[test]
fn omitted_companions_use_the_action_name_and_unit_result() {
    let expanded = expansion("").unwrap();
    for expected in [
        "FooInput for Foo",
        "FooOp for S , input FooInput",
        "FooBinding",
        "struct FooDelivery",
        "result :: worth_query_decl :: facade :: application_schema :: UnitApplicationValueBinding",
    ] {
        assert!(expanded.contains(expected), "{expected}: {expanded}");
    }
}

#[test]
fn an_explicit_delivery_only_replaces_its_own_default() {
    let expanded = expansion("delivery = CustomEvent").unwrap();
    assert!(expanded.contains("struct CustomEvent"), "{expanded}");
    assert!(!expanded.contains("FooDelivery"), "{expanded}");
    assert!(
        expanded.contains("FooOp for S , input FooInput"),
        "{expanded}"
    );
    assert!(expanded.contains("FooBinding"), "{expanded}");
    assert!(
        expanded.contains("UnitApplicationValueBinding"),
        "{expanded}"
    );
}

#[test]
fn a_companion_name_cannot_collide_with_another_companion_or_the_intent() {
    for (keys, name) in [("delivery = FooOp", "FooOp"), ("binding = Foo", "Foo")] {
        let error = expansion(keys).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("action companion name `{name}` is already used by this declaration")
        );
    }
}
