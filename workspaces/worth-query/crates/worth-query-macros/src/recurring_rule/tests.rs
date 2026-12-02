//! A recurring rule expands into its stock parts and refuses a declaration
//! that would install an unauthorized or unidentifiable rule.
use super::expand;

const KEYS: &str = "schema = Schema, identity = \"court.recurrence.v1\", operation = Fire, \
     context = Ctx, entity = Rule, record = records::RuleRecord, row = RuleView, \
     query = ReadRulesBinding, link = HubRules, hub = \"hub\"";

fn expansion(extra: &str, item: &str) -> syn::Result<String> {
    let source = format!("#[worth_query({KEYS}{extra})] {item}");
    let input = syn::parse_str(&source).expect("the court input parses");
    expand(&input).map(|expansion| expansion.to_string())
}

#[test]
fn a_rule_declares_its_operation_write_markers_and_derived_identities() {
    let expanded = expansion(
        ", principal_only, bindings = Codecs",
        "pub struct Recurrence;",
    )
    .expect("the rule expands");
    for emitted in [
        "OperationWrites < Fire > for records :: __WorthRuleRecordColumn_revision",
        "OperationWrites < Fire > for records :: __WorthRuleRecordColumn_lifecycle",
        "OperationWrites < Fire > for records :: __WorthRuleRecordColumn_due_ns",
        "OperationWrites < Fire > for records :: __WorthRuleRecordColumn_fired_count",
        "const NODE : & 'static str = \"court.recurrence.v1.due\"",
        "const CLOCK : & 'static str = \"court.recurrence.v1.clock\"",
        "type Mode = :: worth_query_decl :: facade :: application_schema :: PrincipalOnly",
        ". operation_requires_principal (op)",
        "next_occurrence_on_schedule",
        "Scalar < :: worth_query_host :: facade :: temporal_contribution :: WorthQueryRecurringGate > for Codecs",
    ] {
        assert!(expanded.contains(emitted), "{emitted}\n{expanded}");
    }

    let governed = expansion(", authorize(RunRules)", "struct Recurrence;").unwrap();
    assert!(
        governed.contains("RequiresAbilities < (RunRules ,) >"),
        "{governed}"
    );
    assert!(
        governed.contains("OperationRequiresAbility < Fire > for RunRules"),
        "{governed}"
    );
    assert!(governed.contains(". operation_requires_ability (op , < RunRules > :: reference ())"));
    assert!(!governed.contains("Scalar <"), "{governed}");
}

#[test]
fn a_rule_without_one_authorization_or_with_a_bad_identity_is_refused() {
    for (extra, item, refusal) in [
        ("", "struct Recurrence;", "authorizes its fire operation"),
        (
            ", principal_only, authorize(RunRules)",
            "struct Recurrence;",
            "authorize the fire operation once",
        ),
        (
            ", principal_only, identity = \"again\"",
            "struct Recurrence;",
            "duplicate `identity`",
        ),
        (
            ", principal_only",
            "struct Recurrence { due: u64 }",
            "declares a marker",
        ),
        (
            ", principal_only",
            "struct Recurrence<T>(core::marker::PhantomData<T>);",
            "not generic",
        ),
        (
            ", principal_only, unknown = 1",
            "struct Recurrence;",
            "unknown key",
        ),
    ] {
        let refused = expansion(extra, item)
            .expect_err("the rule is refused")
            .to_string();
        assert!(refused.contains(refusal), "{extra} {item}: {refused}");
    }
    let source = KEYS.replace("\"court.recurrence.v1\"", "\"court recurrence\"");
    let input = syn::parse_str(&format!(
        "#[worth_query({source}, principal_only)] struct Rule;"
    ))
    .unwrap();
    let refused = expand(&input)
        .expect_err("whitespace is refused")
        .to_string();
    assert!(refused.contains("identity is non-empty"), "{refused}");
}
