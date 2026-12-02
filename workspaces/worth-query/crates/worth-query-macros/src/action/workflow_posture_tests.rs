//! An action's workflow posture reaches its mutation binding: `program`
//! requires the program, and `workflow_requirements` guards the action behind
//! a workflow's authority.
use super::expand;

const HEADER: &str = "#[worth_query(schema = S, context = C, namespace = NS, input = I, \
     operation = O, binding = B, result = R, decision = D)]";

fn expansion(flags: &str) -> syn::Result<String> {
    let source = format!(
        "#[worth_query({flags})] {HEADER} \
         struct Issue {{ #[worth_query(scope = Row::COL.key)] key: u64 }}"
    );
    let input = syn::parse_str(&source).expect("the court input parses");
    expand(&input).map(|expansion| expansion.to_string())
}

#[test]
fn workflow_requirements_guard_the_binding_behind_workflow_authority() {
    let guarded = expansion("workflow_requirements = Requirements::occurrence_only()")
        .expect("a guarded action expands");
    assert!(
        guarded.contains(
            "workflow_authority required , workflow_requirements Requirements :: occurrence_only () ,"
        ),
        "{guarded}"
    );
    assert!(!guarded.contains("program required"), "{guarded}");

    let program = expansion("program").expect("a program action expands");
    assert!(program.contains("program required ,"), "{program}");
    assert!(!program.contains("workflow_authority"), "{program}");

    let direct = expansion("principal_only").expect("a direct action expands");
    assert!(!direct.contains("workflow_authority"), "{direct}");
    assert!(!direct.contains("program required"), "{direct}");
}

#[test]
fn workflow_requirements_refuse_a_redundant_program_flag_and_a_second_declaration() {
    let redundant = expansion("program, workflow_requirements = Requirements::occurrence_only()")
        .expect_err("program and workflow requirements together are refused")
        .to_string();
    assert!(
        redundant.contains("which workflow requirements already imply"),
        "{redundant}"
    );
    let twice = expansion(
        "workflow_requirements = Requirements::occurrence_only(), \
         workflow_requirements = Requirements::occurrence_only()",
    )
    .expect_err("a second declaration is refused")
    .to_string();
    assert!(twice.contains("duplicate"), "{twice}");
}
