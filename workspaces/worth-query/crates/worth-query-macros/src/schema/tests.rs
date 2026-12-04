//! Malformed schema markers are refused with an error naming the fix.
use super::expand;

fn refusal(source: &str) -> String {
    let input = syn::parse_str(source).expect("the court input parses");
    expand(&input)
        .expect_err("the marker is refused")
        .to_string()
}

#[test]
fn a_marker_without_exactly_one_role_or_with_a_foreign_key_is_refused() {
    let cases = [
        (
            "#[worth_query(name = \"board\")] struct Board;",
            "needs one role",
        ),
        (
            "#[worth_query(entity, fragment, aspects(A))] struct Task;",
            "exactly one role",
        ),
        (
            "#[worth_query(entity, owner = \"o\", aspects(A))] struct Task;",
            "`owner` does not apply to an `entity`",
        ),
        (
            "#[worth_query(entity, aspects(A), acyclic)] struct Task;",
            "`acyclic` does not apply to an `entity`",
        ),
        (
            "#[worth_query(entity, aspects(A), self_edges = false)] struct Task;",
            "`self_edges` does not apply to an `entity`",
        ),
        (
            "#[worth_query(entity, aspects(A), symmetric)] struct Task;",
            "`symmetric` does not apply to an `entity`",
        ),
        (
            "#[worth_query(entity, aspects(A), recursive(index = \"c\", max_depth = 4, max_pairs = 9))] struct Task;",
            "`recursive` does not apply to an `entity`",
        ),
        (
            "#[worth_query(relation, to = Folder, recursive(index = \"c\", max_depth = 4))] struct Contains;",
            "expected `recursive(index = \"name\", max_depth = <hops>, max_pairs = <pairs>)`",
        ),
        (
            "#[worth_query(relation, to = Folder, recursive(index = \"c\", index = \"d\", max_depth = 4, max_pairs = 9))] struct Contains;",
            "duplicate `index` in `recursive(..)`",
        ),
        (
            "#[worth_query(fragment)] struct Board;",
            "requires `#[worth_query(members = ..)]`",
        ),
        (
            "#[worth_query(relation, to = B, reference(S, F))] struct Link;",
            "also needs `from = Entity`",
        ),
        (
            "#[worth_query(entity, aspects(A), aspects(B))] struct Task;",
            "duplicate `aspects` key",
        ),
        (
            "#[worth_query(entity, aspect(A))] struct Task;",
            "unknown key for #[derive(WorthQuerySchema)]",
        ),
        (
            "#[worth_query(entity = 1, aspects(A))] struct Task;",
            "is a flag and takes no value",
        ),
        (
            "#[worth_query(entity, aspects(A))] struct Task { key: u64 }",
            "use a unit struct",
        ),
        (
            "#[worth_query(entity, aspects(A))] struct Task<T>(T);",
            "declares a marker; use a unit struct",
        ),
    ];
    for (source, expected) in cases {
        let message = refusal(source);
        assert!(message.contains(expected), "{source}: {message}");
    }
}

#[test]
fn a_derived_schema_root_dispatches_declared_correction_members() {
    let input = syn::parse_str(
        "#[worth_query(schema, owner = \"macros\", members(Contribution))] struct BoardSchema;",
    )
    .expect("the schema root parses");
    let expansion = expand(&input).expect("the schema root expands").to_string();
    assert!(
        expansion.contains("fn visit_compensating_action")
            && expansion.contains(
                "visit_compensating_action_type :: < Self , _ , _ > (source_binding , visitor)"
            ),
        "{expansion}"
    );
}
