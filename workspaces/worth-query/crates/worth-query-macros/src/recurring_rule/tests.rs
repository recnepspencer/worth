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
        "column_member (\"revision\") } > > :: WriteMarker",
        "column_member (\"lifecycle\") } > > :: WriteMarker",
        "column_member (\"due_ns\") } > > :: WriteMarker",
        "column_member (\"fired_count\") } > > :: WriteMarker",
        "const NODE : & 'static str = \"court.recurrence.v1.due\"",
        "const CLOCK : & 'static str = \"court.recurrence.v1.clock\"",
        "type Mode = :: worth_query_decl :: facade :: application_schema :: PrincipalOnly",
        "principal_only : []",
        "next_occurrence_on_schedule",
        "Scalar < :: worth_query_host :: facade :: temporal_contribution :: WorthQueryRecurringGate > for Codecs",
    ] {
        assert!(expanded.contains(emitted), "{emitted}\n{expanded}");
    }

    assert!(!expanded.contains("WorthQueryRecurringFire :: new"));

    let governed = expansion(", authorize(RunRules)", "struct Recurrence;").unwrap();
    assert!(
        governed.contains("RequiresAbilities < (RunRules ,) >"),
        "{governed}"
    );
    assert!(governed.contains("requires_abilities : [RunRules]"));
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

#[test]
fn a_hook_uses_the_fire_operation_and_extends_its_access_set() {
    let expanded = expansion(
        ", principal_only, on_fire = effects::create_task, prepare_fire(effects::target, Target), \
         access(read_entities: [Project]; read_relations: [RuleProject]; \
         read_fields: [records::RuleRecord::COL.fired_count, ProjectRecord::COL.key]; \
         creates: [Task]; writes: [records::RuleRecord::COL.fired_count, TaskRecord::COL.title]; \
         links: [ProjectTasks]; creates: [Task];)",
        "struct Recurrence;",
    )
    .unwrap();
    for expected in [
        "read_entities : [Project]",
        "read_relations : [RuleProject]",
        "creates : [Task]",
        "links : [ProjectTasks]",
        "column_member (\"title\") } > > :: WriteMarker",
        "effects :: target",
        "effects :: create_task",
        "& __worth_firing , __worth_decision , __worth_effects",
    ] {
        assert!(expanded.contains(expected), "missing {expected}");
    }
    assert_eq!(expanded.matches("creates : [Task]").count(), 1);
    assert_eq!(
        expanded
            .matches("recurring_fire_invocation_failure")
            .count(),
        2
    );
    let (_, advance) = expanded.rsplit_once("write_field").unwrap();
    assert!(advance.contains("recurring_invocation_failure"));
    assert_eq!(
        expanded.matches("column_member (\"fired_count\")").count(),
        1
    );

    let unprepared = expansion(
        ", principal_only, on_fire = effects::create_task",
        "struct Recurrence;",
    )
    .unwrap();
    assert!(unprepared.contains("& __worth_firing , __worth_effects"));
}

#[test]
fn a_hook_cannot_override_the_operation_authorization() {
    let refusal = expansion(
        ", principal_only, on_fire = create_task, access(requires_abilities: [Other];)",
        "struct Recurrence;",
    )
    .unwrap_err();
    assert!(refusal
        .to_string()
        .contains("unsupported recurring fire access clause"));
    let refusal = expansion(
        ", principal_only, prepare_fire(prepare, Decision)",
        "struct Recurrence;",
    )
    .unwrap_err();
    assert!(refusal.to_string().contains("require `on_fire`"));
}

#[test]
fn single_segment_hooks_keep_their_names_when_invoker_locals_would_shadow_them() {
    let expanded = expansion(
        ", principal_only, on_fire = effects, prepare_fire(reader, Decision)",
        "struct Recurrence;",
    )
    .unwrap();

    for expected in [
        "__worth_reader : & mut",
        "let __worth_decision = reader (",
        "& __worth_firing , __worth_reader)",
        "__worth_effects : & mut",
        "effects (:: worth_query_host",
        "& __worth_firing , __worth_decision , __worth_effects)",
    ] {
        assert!(expanded.contains(expected), "missing {expected}");
    }
}

#[test]
fn schedule_emits_an_optional_handler_with_the_rules_visibility() {
    let expanded = expansion(
        ", principal_only, schedule(actions::ScheduleBinding => Scheduler,)",
        "pub(crate) struct Recurrence;",
    )
    .unwrap();
    for expected in [
        "pub (crate) struct Scheduler",
        "OperationHandler < Schema , actions :: ScheduleBinding > for Scheduler",
        "WorthQueryRecurringScheduleDecision < Schema , Rule >",
        "resolve_optional_entity",
        "__worth_writer",
    ] {
        assert!(expanded.contains(expected), "missing {expected}");
    }
    assert!(!expansion(", principal_only", "struct Recurrence;")
        .unwrap()
        .contains("WorthQueryRecurringScheduleDecision"));
    assert!(expansion(
        ", principal_only, schedule(Binding => Handler), schedule(Other => OtherHandler)",
        "struct Recurrence;",
    )
    .unwrap_err()
    .to_string()
    .contains("duplicate `schedule`"));
}
