use super::*;
#[test]
fn courts_have_one_canonical_target_and_remain_dependency_leaves() {
    let directory = "workspaces/a/crates/a-court-source";
    let manifest = format!("{directory}/Cargo.toml");
    let test_source = format!("{directory}/tests/a_court_source.rs");
    let mut input = Inputs::fixture(&[(&manifest, "[package]\nname='a-court-source'\nautotests=false\n[[test]]\nname='a_court_source'\npath='tests/a_court_source.rs'"), (&test_source, "#[test] fn succeeds() {}")], "");
    input.files.insert(
        format!("{CONFIG}test-workspaces.txt"),
        "workspaces/a | a".into(),
    );
    input
        .files
        .insert(format!("{CONFIG}court-frontier-splits.toml"), "".into());
    let court = Package {
        id: "court".into(),
        name: "a-court-source".into(),
        manifest_path: manifest.clone(),
        targets: vec![Target {
            name: "a_court_source".into(),
            kind: vec!["test".into()],
            src_path: format!("{directory}/tests/a_court_source.rs"),
        }],
        ..Default::default()
    };
    input.graphs.insert(
        "workspaces/a/Cargo.toml".into(),
        Metadata {
            packages: vec![court],
            workspace_members: vec!["court".into()],
            ..Default::default()
        },
    );
    assert!(check(&input).is_empty());
    let graph = input.graphs.remove("workspaces/a/Cargo.toml").unwrap();
    input.graphs.insert("Cargo.toml".into(), graph);
    input
        .files
        .insert(format!("{CONFIG}test-workspaces.txt"), ". | a".into());
    assert!(
        check(&input).is_empty(),
        "the root registration uses the same metadata session"
    );
    let graph = input.graphs.remove("Cargo.toml").unwrap();
    input.graphs.insert("workspaces/a/Cargo.toml".into(), graph);
    input.files.insert(
        format!("{CONFIG}test-workspaces.txt"),
        "workspaces/a | a".into(),
    );
    input
        .graphs
        .get_mut("workspaces/a/Cargo.toml")
        .unwrap()
        .packages[0]
        .targets
        .clear();
    assert!(check(&input)
        .iter()
        .any(|d| d.message.contains("canonical")));
    input
        .graphs
        .get_mut("workspaces/a/Cargo.toml")
        .unwrap()
        .packages[0]
        .dependencies
        .push(Dependency {
            name: "other-court-root".into(),
            ..Default::default()
        });
    assert!(check(&input).iter().any(|d| d.message.contains("leaf")));
}
#[test]
fn products_cannot_hide_integration_tests_in_the_file_list() {
    let manifest = "workspaces/a/crates/product/Cargo.toml";
    let mut input = Inputs::fixture(&[(manifest, "[package]\nname='product'")], "");
    input.files.insert(
        format!("{CONFIG}test-workspaces.txt"),
        "workspaces/a | a".into(),
    );
    input
        .files
        .insert(format!("{CONFIG}court-frontier-splits.toml"), "".into());
    input.graphs.insert(
        "workspaces/a/Cargo.toml".into(),
        Metadata {
            packages: vec![Package {
                id: "product".into(),
                name: "product".into(),
                manifest_path: manifest.into(),
                ..Default::default()
            }],
            workspace_members: vec!["product".into()],
            ..Default::default()
        },
    );
    assert!(check(&input).is_empty());
    input
        .paths
        .insert("workspaces/a/crates/product/tests/hidden.rs".into());
    assert!(check(&input).iter().any(|d| d.code == Code::Topology));
}
#[test]
fn dependency_denials_and_allowlists_reject_only_disallowed_edges() {
    let p = Package {
        name: "source".into(),
        dependencies: vec![Dependency {
            name: "target".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    for (key, policy) in [
        (
            "dependency_denials",
            "sources=['source']\nforbidden_targets=['target']",
        ),
        (
            "source_dependency_allowlists",
            "sources=['source']\nallowed_targets=[]",
        ),
        (
            "dependency_target_allowlists",
            "governed_source_prefixes=['source']\ntarget='target'\nallowed_sources=[]",
        ),
    ] {
        let rule = toml::from_str(policy).unwrap();
        assert_eq!(dependencies(key, &rule, &p).len(), 1);
        let good = Package {
            name: "elsewhere".into(),
            ..Default::default()
        };
        assert!(dependencies(key, &rule, &good).is_empty());
    }
}
#[test]
fn store_firewall_follows_package_roots_for_every_dependency_kind() {
    let config: toml::Value = toml::from_str(include_str!("../../config/road1.toml")).unwrap();
    let rule = table(&config, "dependency_denials")
        .into_iter()
        .find(|rule| !strings(rule, "source_roots").is_empty())
        .expect("Store workspace firewall");
    let mut store = Package {
        name: "store-tool".into(),
        manifest_path: "workspaces/worth-store/tools/store-tool/Cargo.toml".into(),
        ..Default::default()
    };
    for kind in [None, Some("dev".into()), Some("build".into())] {
        store.dependencies.push(Dependency {
            name: "query-side-oracle".into(),
            path: Some("workspaces/worth-query/crates/query-side-oracle".into()),
            kind,
            ..Default::default()
        });
    }
    assert_eq!(dependencies("dependency_denials", rule, &store).len(), 3);
    store.manifest_path = "workspaces/worth-query/crates/court/Cargo.toml".into();
    assert!(dependencies("dependency_denials", rule, &store).is_empty());
}
#[test]
fn categories_follow_top_level_directory_segments() {
    assert!(category_valid("process/serial/settlement.rs"));
    assert!(category_valid("sources/original/compile_fail/binding.rs"));
    assert!(!category_valid("settlement/process/actor.rs"));
    assert!(!category_valid("fast/settlement.rs"));
}
#[test]
fn dependency_contracts_preserve_exact_versions_defaults_and_features() {
    let rule = toml::from_str("workspace_manifest='Cargo.toml'\nsources=['source']\nallowed_targets=['target']\nguidance='exact admission'\n[[dependency_contracts]]\ntarget='target'\nversion_requirement='=0.2.21'\nuses_default_features=true\nfeatures=[]").unwrap();
    for (req, defaults, features, denied) in [
        ("=0.2.21", true, vec![], false),
        ("^0.2.21", true, vec![], true),
        ("=0.2.21", false, vec![], true),
        ("=0.2.21", true, vec!["extra"], true),
    ] {
        let package = Package {
            name: "source".into(),
            dependencies: vec![Dependency {
                name: "target".into(),
                path: None,
                kind: None,
                req: req.into(),
                uses_default_features: defaults,
                features: features.into_iter().map(str::to_owned).collect(),
            }],
            ..Default::default()
        };
        assert_eq!(
            !dependencies("source_dependency_allowlists", &rule, &package).is_empty(),
            denied
        );
    }
}
#[test]
fn product_dependencies_on_testkits_are_dev_only() {
    let manifest = "workspaces/a/crates/product/Cargo.toml";
    let mut input = Inputs::fixture(&[(manifest, "[package]\nname='product'")], "");
    input.files.insert(
        format!("{CONFIG}test-workspaces.txt"),
        "workspaces/a | a".into(),
    );
    input
        .files
        .insert(format!("{CONFIG}court-frontier-splits.toml"), "".into());
    input.graphs.insert(
        "workspaces/a/Cargo.toml".into(),
        Metadata {
            packages: vec![Package {
                id: "product".into(),
                name: "product".into(),
                manifest_path: manifest.into(),
                dependencies: vec![Dependency {
                    name: "a-testkit".into(),
                    kind: Some("dev".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            workspace_members: vec!["product".into()],
            ..Default::default()
        },
    );
    assert!(check(&input).is_empty());
    for kind in [None, Some("build".into())] {
        input
            .graphs
            .get_mut("workspaces/a/Cargo.toml")
            .unwrap()
            .packages[0]
            .dependencies[0]
            .kind = kind;
        assert!(check(&input)
            .iter()
            .any(|d| d.message.contains("testkit authority")));
    }
}

#[test]
fn dependency_exclusion_names_one_composition_owner_without_excluding_its_neighbors() {
    let rule = toml::from_str("sources=[]\nsource_prefixes=['query-']\nexclude_sources=['query-host']\nforbidden_targets=[]\nforbidden_target_prefixes=['store-']").unwrap();
    for (name, denied) in [
        ("query-host", false),
        ("query-host-extra", true),
        ("query-engine", true),
    ] {
        let package = Package {
            name: name.into(),
            dependencies: vec![Dependency {
                name: "store-application".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            !dependencies("dependency_denials", &rule, &package).is_empty(),
            denied
        );
    }
}

#[test]
fn explicit_testkits_allow_dev_edges_and_refuse_normal_and_build_edges() {
    let mut input = Inputs::fixture(&[], "dev_only_dependencies = ['simulation']");
    for kind in [Some("dev"), None, Some("build")] {
        input.graphs.insert(
            "Cargo.toml".into(),
            Metadata {
                packages: vec![Package {
                    name: "consumer".into(),
                    manifest_path: "crates/consumer/Cargo.toml".into(),
                    dependencies: vec![Dependency {
                        name: "simulation".into(),
                        kind: kind.map(str::to_owned),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            },
        );
        let diagnostics = dev_only::check(&input);
        if kind == Some("dev") {
            assert!(diagnostics.is_empty());
        } else {
            assert_eq!(diagnostics.len(), 1);
            assert!(diagnostics[0].message.contains("consumer -> simulation"));
        }
    }
}
mod global_substrate;
