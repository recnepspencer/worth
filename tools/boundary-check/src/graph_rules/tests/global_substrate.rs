use super::*;

const ROAD: &str = include_str!("../../../config/road1.toml");

#[test]
fn global_substrate_dependency_firewall() {
    let config = toml::from_str(ROAD).unwrap();
    let rule = table(&config, "source_dependency_allowlists")
        .into_iter()
        .find(|rule| {
            strings(rule, "sources")
                .iter()
                .any(|name| name == "worth-global-substrate")
        })
        .expect("global substrate dependency policy");
    let mut substrate = Package {
        name: "worth-global-substrate".into(),
        dependencies: vec![Dependency {
            name: "worth-proof".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(dependencies("source_dependency_allowlists", rule, &substrate).is_empty());
    substrate.dependencies.push(Dependency {
        name: "worth-relational".into(),
        ..Default::default()
    });
    assert_eq!(
        dependencies("source_dependency_allowlists", rule, &substrate).len(),
        1,
    );
}

#[test]
fn branch_and_global_owners_reject_each_others_identifiers() {
    let paths = [
        ("workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/contract.rs", "GlobalRelationalWorld"),
        ("workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/contract.rs", "GlobalSnapshotReader"),
        ("workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/contract.rs", "SubstrateSeq"),
        ("crates/worth-runtime-world/src/global_relational/contract.rs", "MergeSession"),
    ];
    for (path, forbidden) in paths {
        let allowed = Inputs::fixture(&[(path, "struct Observation;")], ROAD);
        assert!(crate::text_rules::check(&allowed).is_empty(), "{path}");
        let denied = format!("type Observation = {forbidden};");
        let source = Inputs::fixture(&[(path, &denied)], ROAD);
        let findings = crate::text_rules::check(&source);
        assert_eq!(findings.len(), 1, "{path}");
        assert!(findings[0].message.contains(forbidden), "{path}");
    }
}
