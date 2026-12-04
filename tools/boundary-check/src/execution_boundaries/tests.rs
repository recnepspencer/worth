use super::*;
use std::collections::{BTreeMap, BTreeSet};

const LOW: &str = "worth-query-execution-lower";
const HIGH: &str = "worth-query-execution-higher";
const FACADE: &str = "worth-query-execution";
const KERNEL: &str = "worth-query-execution-kernel";

fn fixture(sources: &[(&str, &str, &str)], config: &[(&str, &str)]) -> Findings {
    let mut files: Files = [
        ("road1.toml", include_str!("../../config/road1.toml")),
        (
            TWIN_POLICY,
            include_str!("../../config/execution-source-twins.toml"),
        ),
        (
            RATCHET_POLICY,
            include_str!("../../config/execution-ratchets.toml"),
        ),
        (
            CONTRACT_REGISTRY,
            include_str!("../../config/execution-contracts.toml"),
        ),
    ]
    .into_iter()
    .chain(config.iter().copied())
    .map(|(name, data)| (format!("{CONFIG}{name}"), data.to_owned()))
    .collect();
    let mut manifests = BTreeMap::new();
    for (package, path, source) in sources {
        files.insert(format!("crates/{package}/{path}"), (*source).to_owned());
        manifests.insert(
            format!("crates/{package}/Cargo.toml"),
            toml::from_str(&format!("[package]\nname = \"{package}\"")).unwrap(),
        );
    }
    inventory(&files, &manifests, Path::new("/source")).unwrap()
}

fn assert_ratchet(rule: Rule, valid: &[(&str, &str, &str)], violation: &[(&str, &str, &str)]) {
    let zero = Baseline::parse(&Findings::default().counts()).unwrap();
    let legal = fixture(valid, &[]);
    let illegal = fixture(violation, &[]);
    assert_eq!(legal.count(rule), 0);
    assert!(illegal.count(rule) > 0);
    let result = illegal.check(&zero);
    let index = Rule::ALL.iter().position(|r| *r == rule).unwrap() + 1;
    assert!(result
        .iter()
        .any(|entry| entry.subject == format!("F{index}")));
}

#[test]
fn split_module_is_reported_only_when_it_has_multiple_owners() {
    assert_ratchet(
        Rule::Modules,
        &[
            (LOW, "src/lib.rs", "mod domain_computation {}"),
            (HIGH, "src/lib.rs", "mod application_entry {}"),
        ],
        &[
            (LOW, "src/lib.rs", "mod domain_computation {}"),
            (HIGH, "src/lib.rs", "mod domain_computation {}"),
        ],
    );
}

#[test]
fn domain_computation_children_have_one_owner() {
    let path = "src/domain_computation/mod.rs";
    assert_ratchet(
        Rule::Modules,
        &[
            (LOW, path, "mod authorization;"),
            (HIGH, path, "mod managed_run;"),
        ],
        &[
            (LOW, path, "mod authorization;"),
            (HIGH, path, "mod authorization;"),
        ],
    );
}

#[test]
fn primary_graph_children_share_one_logical_scope() {
    let root = (LOW, "src/primary_graph/mod.rs", "mod admission;");
    let nested = "src/domain_computation/primary_graph/mod.rs";
    assert_ratchet(
        Rule::Modules,
        &[root, (HIGH, nested, "mod settlement;")],
        &[root, (HIGH, nested, "mod admission;")],
    );
}

fn lines(count: usize, same: usize) -> (String, String) {
    let left = (0..count)
        .map(|i| format!("const A{i}: u32 = {i};\n"))
        .collect();
    let right = (0..count)
        .map(|i| {
            format!(
                "const {}{i}: u32 = {i};\n",
                if i < same { "A" } else { "B" }
            )
        })
        .collect();
    (left, right)
}

#[test]
fn normalized_same_path_copies_respect_both_thresholds_and_exceptions() {
    for (size, shared, name, count) in [
        (20, 20, "admission.rs", 1),
        (20, 0, "admission.rs", 0),
        (20, 12, "admission.rs", 1),
        (20, 11, "admission.rs", 0),
        (19, 19, "admission.rs", 0),
        (20, 20, "inline_type_sizes.rs", 0),
    ] {
        let (left, right) = lines(size, shared);
        let right = format!("// Intentional layout change in the fixture.\n\n{right}");
        let path = format!("src/{name}");
        let findings = fixture(&[(LOW, &path, &left), (HIGH, &path, &right)], &[]);
        assert_eq!(findings.count(Rule::Twins), count, "{size}/{shared} {name}");
    }
}

#[test]
fn module_mounts_cannot_borrow_another_crates_tree() {
    assert_ratchet(
        Rule::Twins,
        &[
            (
                LOW,
                "src/lib.rs",
                r#"#[path = "admission.rs"] mod admission;"#,
            ),
            (HIGH, "src/admission.rs", "struct Admission;"),
        ],
        &[
            (
                LOW,
                "src/lib.rs",
                r#"
            mod nested {
                #[cfg_attr(unix, path = "../../../worth-query-execution-higher/src/admission.rs")]
                mod admission;
            }
        "#,
            ),
            (HIGH, "src/admission.rs", "struct Admission;"),
        ],
    );
}

#[test]
fn lower_trait_requires_a_registered_implementation_direction() {
    let low = (LOW, "src/lib.rs", "pub trait Publication {}");
    let high = (HIGH, "src/lib.rs",
        "use worth_query_execution_lower::Publication as Contract; struct Writer; impl Contract for Writer {}");
    assert_ratchet(Rule::Traits, &[low], &[low, high]);
    let registry = r#"[[contracts]]
        trait_path = "worth_query_execution_lower::Publication"
        owner = "worth-query-execution-lower"
        implementation = "worth-query-execution-higher"
        reason = "Writer implements publication custody at the installed boundary."
    "#;
    assert_eq!(
        fixture(&[low, high], &[(CONTRACT_REGISTRY, registry)]).count(Rule::Traits),
        0
    );
}

#[test]
fn type_erasure_and_downcasts_are_counted_as_code() {
    assert_ratchet(
        Rule::Erasure,
        &[(
            LOW,
            "src/lib.rs",
            r#"const DOCUMENTATION: &str = "dyn Any and downcast_ref"; // outer_application_any"#,
        )],
        &[(
            LOW,
            "src/lib.rs",
            "fn outer_application_any(x: &dyn std::any::Any) { x.downcast_ref::<u8>(); }",
        )],
    );
}

#[test]
fn same_named_delegation_to_a_foreign_receiver_is_counted() {
    let owner = (
        LOW,
        "src/lib.rs",
        "pub struct Draft; impl Draft { pub fn commit(&self) {} }",
    );
    assert_ratchet(Rule::Forwarding,
        &[owner, (HIGH, "src/lib.rs",
          "use worth_query_execution_lower::Draft; fn complete(draft: Draft) { draft.commit() }")],
        &[owner, (HIGH, "src/lib.rs",
          "use worth_query_execution_lower::Draft; fn commit(draft: Draft) { draft.commit() }")]);
}

#[test]
fn only_the_composition_facade_may_reexport_foreign_execution_items() {
    let owner = (LOW, "src/lib.rs", "pub struct Draft;");
    let export = "pub use worth_query_execution_lower::{Draft};";
    assert_ratchet(
        Rule::Reexports,
        &[owner, (FACADE, "src/lib.rs", export)],
        &[owner, (HIGH, "src/facade.rs", export)],
    );
}

#[test]
fn public_declarations_require_a_facade_or_downstream_use() {
    let owner = (
        LOW,
        "src/lib.rs",
        "mod result { pub struct Receipt; } pub mod facade { pub use super::result::*; }",
    );
    assert_ratchet(
        Rule::Unreachable,
        &[owner],
        &[(LOW, "src/lib.rs", "mod result { pub struct Receipt; }")],
    );
    let imported = fixture(
        &[
            (LOW, "src/lib.rs", "pub struct Receipt;"),
            (
                HIGH,
                "src/lib.rs",
                "use worth_query_execution_lower::Receipt; fn inspect(_: Receipt) {}",
            ),
        ],
        &[],
    );
    assert_eq!(imported.count(Rule::Unreachable), 0);
    let unrelated = fixture(
        &[
            (LOW, "src/lib.rs", "pub struct Receipt;"),
            (
                HIGH,
                "src/lib.rs",
                "mod result { pub(crate) struct Receipt; } use result::Receipt;",
            ),
        ],
        &[],
    );
    assert_eq!(unrelated.count(Rule::Unreachable), 1);
}

#[test]
fn explicitly_deprecated_or_legacy_public_aliases_are_counted() {
    assert_ratchet(
        Rule::Compatibility,
        &[(LOW, "src/lib.rs", "pub type RetainedRows = Vec<u32>;")],
        &[(LOW, "src/lib.rs", "pub type LegacyRetainedRows = Vec<u32>;")],
    );
}

#[test]
fn kernel_identifiers_exclude_the_feature_domains() {
    assert_ratchet(
        Rule::KernelNames,
        &[
            (KERNEL, "src/lib.rs", "struct CommitEffect; // WorkflowPlan"),
            (HIGH, "src/lib.rs", "struct WorkflowPlan;"),
        ],
        &[(
            KERNEL,
            "src/lib.rs",
            "struct WorkflowPlan; struct RequiredInvariant;",
        )],
    );
}

#[test]
fn baselines_can_shrink_and_twin_debt_cannot_be_recorded() {
    let zero = Findings::default().counts();
    let empty = Baseline::parse(&zero).unwrap();
    let split = Baseline::parse(&zero.replace("F1 = 0", "F1 = 1")).unwrap();
    assert!(empty.regressions(&split).is_empty());
    assert_eq!(split.regressions(&empty)[0].subject, "F1");
    assert!(Baseline::parse(&zero.replace("F2 = 0", "F2 = 1")).is_err());
}

#[test]
fn split_pub_guard_reports_local_functions_and_modules() {
    let empty = split_pub_baseline::update(&BTreeSet::new(), None, true).unwrap();
    let files = Files::from([(split_pub_baseline::PATH.into(), empty)]);
    let findings = fixture(
        &[
            (
                LOW,
                "src/lib.rs",
                "
                pub mod primary_graph {
                    pub struct Receipt;
                    impl Receipt { pub fn crate_local_member(&self) {} }
                    pub fn crate_local() {}
                    pub(crate) fn private() {}
                    fn local(receipt: Receipt) { crate_local(); receipt.crate_local_member(); }
                }
                pub mod facade { pub use crate::primary_graph; }
                pub mod unused {}
            ",
            ),
            (
                HIGH,
                "src/lib.rs",
                "
                use worth_query_execution_lower::facade::primary_graph::Receipt;
                fn inspect(_: Receipt) {}
            ",
            ),
        ],
        &[],
    );
    let diagnostics = split_pub_baseline::check(&findings, &files).unwrap();
    let subjects: Vec<_> = diagnostics
        .iter()
        .map(|entry| entry.subject.as_str())
        .collect();
    assert_eq!(
        subjects,
        [
            "worth_query_execution_lower::primary_graph::Receipt::crate_local_member",
            "worth_query_execution_lower::primary_graph::crate_local",
            "worth_query_execution_lower::unused",
        ]
    );
    assert!(diagnostics
        .iter()
        .all(|entry| entry.message.contains("make it pub(crate) or delete it")));
}

#[test]
fn closed_factory_callers_keep_the_registered_split_item_public() {
    let empty = split_pub_baseline::update(&BTreeSet::new(), None, true).unwrap();
    let policy = format!("{CONFIG}certification-construction-callers.txt");
    let files = Files::from([
        (split_pub_baseline::PATH.into(), empty),
        (policy, "query-original-withdrawal app/src/lib.rs\n".into()),
    ]);
    let findings = fixture(
        &[(
            FACADE,
            "src/lib.rs",
            "pub fn withdraw_no_effect_original_operation_in_advancement() {}",
        )],
        &[],
    );
    assert_eq!(findings.count(Rule::Unreachable), 1);
    assert!(split_pub_baseline::check(&findings, &files)
        .unwrap()
        .is_empty());
}

#[test]
fn public_module_reexports_serve_their_actual_audience() {
    let lower = (
        LOW,
        "src/lib.rs",
        "pub mod submod { pub struct Receipt; impl Receipt { pub fn member(&self) {} } }",
    );
    let composition = (
        FACADE,
        "src/lib.rs",
        "pub use worth_query_execution_lower::submod;",
    );
    let restricted = (
        FACADE,
        "src/lib.rs",
        "pub(crate) use worth_query_execution_lower::submod;",
    );
    assert_eq!(
        fixture(&[lower, restricted], &[]).count(Rule::Unreachable),
        2
    );
    let internal = fixture(&[lower, composition], &[]);
    assert_eq!(internal.count(Rule::Unreachable), 1);
    assert_eq!(internal.split_pub.len(), 2);

    let host = "worth-query-host";
    let facade = (
        host,
        "src/facade.rs",
        "pub use worth_query_execution::submod;",
    );
    let public_host = (host, "src/lib.rs", "pub mod facade;");
    let private_host = (host, "src/lib.rs", "mod facade;");
    assert!(fixture(&[lower, composition, public_host, facade], &[])
        .split_pub
        .is_empty());
    let private = fixture(&[lower, composition, private_host, facade], &[]);
    assert_eq!(private.split_pub.len(), 2);
}
