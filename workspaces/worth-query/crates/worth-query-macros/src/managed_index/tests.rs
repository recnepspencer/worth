//! Grammar and hygiene unit tests for `#[derive(WorthManagedIndex)]`.
use super::expand;

fn refusal(source: &str) -> String {
    let input = syn::parse_str(source).expect("test input parses");
    expand(&input)
        .expect_err("input must be refused")
        .to_string()
}

#[test]
fn malformed_managed_indexes_are_refused() {
    let cases = [
        (
            "#[worth_query(schema = S, entity = E, source = Src)] struct MissingProbe;",
            "requires `probe = ValueType` or `probe_binding = BindingType`",
        ),
        (
            "#[worth_query(schema = S, entity = E, source = Src, probe = P, probe_binding = PB)] \
             struct BothProbes;",
            "specify either `probe = ValueType` or `probe_binding = BindingType`, not both",
        ),
        (
            "#[worth_query(schema = S, entity = E, source = Src, probe = P, provider_version = 0)] \
             struct ZeroVer;",
            "`provider_version` must be at least 1",
        ),
        (
            "#[worth_query(schema = S, entity = E, source = Src, probe = P, name = \"\")] \
             struct EmptyName;",
            "`name` must be non-empty",
        ),
        (
            "#[worth_query(schema = S, entity = E, source = Src, probe = P)] \
             struct NotUnit { x: i64 }",
            "declares a marker; use a unit struct",
        ),
        (
            "#[worth_query(schema = S, entity = E, source = Src, probe = P, bad = 1)] \
             struct UnknownKey;",
            "unknown key for #[derive(WorthManagedIndex)]",
        ),
        (
            "#[worth_index(schema = S, entity = E, record = E, source = Src, probe = P)] \
             struct BothEntityRecord;",
            "specify either `entity = Entity` or `record = Entity`, not both",
        ),
        (
            "#[worth_index(schema = S, record = E, source = Src, probe = P, provider = \"a\", namespace = \"b\")] \
             struct BothProvNs;",
            "specify either `provider = \"..\"` or `namespace = \"..\"`, not both",
        ),
        (
            "#[worth_index(schema = S, record = E, source = Src, probe = P, version = 1, provider_version = 1)] \
             struct BothVer;",
            "specify either `version = N` or `provider_version = N`, not both",
        ),
        (
            "#[worth_index(schema = S, record = E, source = Src, probe = P, kind = text_prefix(a, b))] \
             struct BadKindArity;",
            "unsupported `kind = text_prefix(..)` or wrong argument count",
        ),
        (
            "#[worth_index(schema = S, record = E, source = Src, probe = P, \
             kind = interval_1d(start(), end()), refinement = Some(refinement()))] \
             struct StockIndexWithRefinement;",
            "a stock managed index kind refines with one row function",
        ),
    ];
    for (source, expected) in cases {
        let message = refusal(source);
        assert!(message.contains(expected), "{source}: {message}");
    }
}

#[test]
fn valid_managed_index_expands_with_checked_tree_defaults_and_overrides() {
    let input = syn::parse_str(
        "#[worth_query(schema = Schema, entity = Equipment, source = EquipmentSource, probe = QueryBox2D)] \
         pub struct EquipmentBoxIndex;",
    )
    .unwrap();
    let expanded = expand(&input).unwrap().to_string();
    assert!(
        expanded.contains("ApplicationManagedIndexBinding"),
        "{expanded}"
    );
    assert!(
        expanded.contains("WorthQueryDefaultValueBinding"),
        "{expanded}"
    );
    assert!(expanded.contains("\"equipment_box_index\""), "{expanded}");
    assert!(
        expanded.contains("\"worth.managed_index.equipment_box_index.v1\""),
        "{expanded}"
    );
    assert!(expanded.contains("BinarySourceTree"), "{expanded}");
    assert!(expanded.contains("CheckedSummarySourceTree"), "{expanded}");
    assert!(expanded.contains("AdmitRebuild"), "{expanded}");

    let explicit = syn::parse_str(
        "#[worth_query(schema = Schema, entity = Task, source = Source, \
         probe_binding = StringApplicationValueBinding, name = \"titles\", \
         provider = \"custom.titles.v2\", provider_version = 2, \
         structure = Opaque, membership = Candidates, maintenance = WhenRequired)] \
         pub struct TitleIdx;",
    )
    .unwrap();
    let expanded = expand(&explicit).unwrap().to_string();
    assert!(
        expanded.contains("StringApplicationValueBinding"),
        "{expanded}"
    );
    assert!(expanded.contains("\"titles\""), "{expanded}");
    assert!(expanded.contains("\"custom.titles.v2\""), "{expanded}");
    assert!(expanded.contains("Opaque"), "{expanded}");
    assert!(expanded.contains("Candidates"), "{expanded}");
    assert!(expanded.contains("WhenRequired"), "{expanded}");

    let target_dx = syn::parse_str(
        "#[worth_index(schema = Schema, record = Task, source = Source, probe = FocusWindow, \
         kind = interval_1d(TaskRow::start(), TaskRow::end()), \
         namespace = \"daymark.focus_overlap\", version = 2, \
         refinement = Some(exact::focus), summary = FocusEnvelope)] \
         pub struct FocusOverlapIndex;",
    )
    .unwrap();
    let expanded_dx = expand(&target_dx).unwrap().to_string();
    assert!(
        expanded_dx.contains("\"daymark.focus_overlap.v2\""),
        "{expanded_dx}"
    );
    assert!(
        expanded_dx.contains("WorthQueryApplicationManagedIndexRegistration"),
        "{expanded_dx}"
    );
    assert!(
        expanded_dx.contains("WorthQueryInterval1DIndex"),
        "{expanded_dx}"
    );
    assert!(
        expanded_dx.contains("with_predicate_routing"),
        "{expanded_dx}"
    );
    assert!(
        expanded_dx.contains("row_local (\"daymark.focus_overlap.v2.refinement\" , 2u32)"),
        "{expanded_dx}"
    );
    assert!(
        expanded_dx.contains("with_row_refinement (exact :: focus) . with_fold ()"),
        "{expanded_dx}"
    );
    assert!(
        expanded_dx.contains("type Summary = FocusEnvelope"),
        "{expanded_dx}"
    );
}

#[test]
fn typed_predecessor_and_child_key_lower_to_admitted_source_routes() {
    let input = syn::parse_quote! {
        #[worth_index(
            schema = Schema, entity = Task, source = ReadTasks, probe = String,
            source_scope = ordered_predecessor(Previous<T>),
            kind = text_prefix(child_key(TaskView::child(), ChildView::label()))
        )]
        pub struct ByLabel<T: 'static>(core::marker::PhantomData<T>);
    };
    let code = super::expand(&input).unwrap().to_string();
    assert!(code.contains(":: OrderedPredecessor"));
    assert!(code.contains("ORDERED_PREDECESSOR_RELATION"));
    assert!(code.contains("Previous < T > as"));
    assert!(code.contains("WorthQueryOrderedChildKey :: new"));
}
