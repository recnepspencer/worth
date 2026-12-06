//! Group syntax and the grouped derive's effective action contract.
use super::ActionGroup;
use syn::parse::{ParseStream, Parser};
use syn::DeriveInput;

const DEFAULTS: &str = "schema = Schema, context = Desktop, namespace = APP, member, program,
     scope = Row::COL.key, scope_const = DEFAULT_KEY";

fn expand_actions(defaults: &str, actions: &str) -> syn::Result<Vec<String>> {
    let group: ActionGroup = syn::parse_str(&format!("{defaults}; {actions}"))?;
    (|input: ParseStream<'_>| {
        let mut expansions = Vec::new();
        while !input.is_empty() {
            expansions.push(crate::action::expand(&input.parse::<DeriveInput>()?)?.to_string());
        }
        Ok(expansions)
    })
    .parse2(group.expand())
}

#[test]
fn actions_inherit_coordinates_and_override_scope_and_result_independently() {
    let expanded = expand_actions(
        DEFAULTS,
        "#[worth_query(decision = WriteDecision, authorize(Edit), access())]
         struct Write;
         #[worth_query(scope = OtherRow::COL.id, result = Count, member = \"count_other\",
             decision = CountDecision, principal_only, access())]
         struct CountOther;",
    )
    .unwrap();
    for expected in [
        "WriteOp for Schema",
        "context Desktop",
        "APP , \"write\"",
        "Row :: COL . key",
        "DEFAULT_KEY",
        "program required",
        "UnitApplicationValueBinding",
        "requires_abilities : [Edit]",
    ] {
        assert!(
            expanded[0].contains(expected),
            "{expected}: {}",
            expanded[0]
        );
    }
    for expected in [
        "OtherRow :: COL . id",
        "DEFAULT_KEY",
        "APP , \"count_other\"",
        "result Count",
        "principal_only : []",
    ] {
        assert!(
            expanded[1].contains(expected),
            "{expected}: {}",
            expanded[1]
        );
    }
}

#[test]
fn local_scope_forms_replace_the_fixed_default() {
    let expanded = expand_actions(
        DEFAULTS,
        "#[worth_query(decision = D, principal_only, access(), principal_scope = ActorRow::COL.id)]
         struct Act;
         #[worth_query(decision = D, principal_only, access(), scope_value = route)]
         struct Route;
         #[worth_query(decision = D, principal_only, access())]
         struct Read { #[worth_query(scope = ReadRow::COL.id)] id: u64 }",
    )
    .unwrap();
    for (tokens, expected) in expanded.iter().zip(["ActorRow", "route", "ReadRow"]) {
        assert!(tokens.contains(expected), "{tokens}");
        assert!(!tokens.contains("DEFAULT_KEY"), "{tokens}");
    }
}

#[test]
fn every_grouped_action_declares_its_authority_access_and_decision() {
    for (keys, expected) in [
        (
            "decision = D, access()",
            "`authorize(...)` or `principal_only`",
        ),
        ("decision = D, principal_only, body", "`access(...)`"),
        ("principal_only, access(), body", "`decision = ..`"),
    ] {
        let error =
            expand_actions(DEFAULTS, &format!("#[worth_query({keys})] struct Foo;")).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("a grouped action requires {expected}")
        );
    }
}

#[test]
fn group_and_action_syntax_report_invalid_and_duplicate_keys() {
    for (defaults, keys, expected) in [
        ("schema = S, schema = T", "", "duplicate `schema` key"),
        ("member, member", "", "duplicate `member` key"),
        ("program, program", "", "duplicate `program` key"),
        ("authorize(Edit)", "", "expected an action group default"),
        (DEFAULTS, "program, program, ", "duplicate `program` key"),
        (
            DEFAULTS,
            "unknown, ",
            "unknown key for #[derive(WorthQueryAction)]",
        ),
    ] {
        let error = expand_actions(
            defaults,
            &format!(
                "#[worth_query({keys}decision = D,
            principal_only, access())] struct Foo;"
            ),
        )
        .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    let error = syn::parse_str::<ActionGroup>("schema = Schema")
        .err()
        .expect("missing separator");
    assert!(error.to_string().contains("expected `;`"), "{error}");
}
