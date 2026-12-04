use super::*;

fn check(path: &str, source: &str) -> Vec<Diagnostic> {
    let manifest = toml::from_str(source).unwrap();
    let owned = [ARCHIVE, "worth-query-macros", "worth-query-host"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    manifest_features(&format!("{path}/Cargo.toml"), &manifest, &owned)
}

#[test]
fn approved_query_manifests_preserve_full_defaults_and_optional_edges() {
    let host =
        include_str!("../../../../workspaces/worth-query/crates/worth-query-host/Cargo.toml");
    let decl =
        include_str!("../../../../workspaces/worth-query/crates/worth-query-decl/Cargo.toml");
    let macros =
        include_str!("../../../../workspaces/worth-query/crates/worth-query-macros/Cargo.toml");
    for (path, manifest) in [(HOST, host), (DECL, decl), (MACROS, macros)] {
        assert!(check(path, manifest).is_empty(), "{path}");
        assert!(!check(
            path,
            &manifest.replace("default = [\"full\"]", "default = []")
        )
        .is_empty());
        assert!(!check(
            path,
            &manifest.replace("[features]", "[features]\ntesting = []")
        )
        .is_empty());
    }
    assert!(!check(HOST, &host.replace(", optional = true", "")).is_empty());
    assert!(!check(
        HOST,
        &host.replace(
            "dep:worth-query-package-archive",
            "worth-query-package-archive"
        )
    )
    .is_empty());
    assert!(!check(DECL, &decl.replace(", default-features = false", "")).is_empty());
}

#[test]
fn feature_exceptions_are_limited_to_the_approved_source_and_dependency() {
    let signal = "[features]\nprofile-compact = []";
    assert!(check("crates/worth-signal", signal).is_empty());
    assert!(!check("crates/other", signal).is_empty());
    assert!(!check("crates/other", "[features]").is_empty());
    assert!(!check(
        "crates/other",
        "[dependencies]\narchive = { package = 'worth-query-package-archive', optional = true }"
    )
    .is_empty());
    assert!(!check(
        "crates/other",
        "[dependencies]\nquery = { package = 'worth-query-host', features = [] }"
    )
    .is_empty());
    assert!(!check(
        "crates/other",
        "[dependencies]\nquery = { package = 'worth-query-host', default-features = false }"
    )
    .is_empty());

    assert!(predicate_allowed(&format!("{HOST}/src/lib.rs"), "archives"));
    assert!(predicate_allowed(&format!("{DECL}/src/lib.rs"), NAMING));
    assert!(!predicate_allowed(
        &format!("{DECL}/src/lib.rs"),
        "archives"
    ));
    assert!(!predicate_allowed(&format!("{HOST}/src/lib.rs"), "testing"));
    assert!(!predicate_allowed(&format!("{HOST}/src/lib.rs"), "signal"));
    assert!(!predicate_allowed(
        "crates/worth-signal-wasm/src/lib.rs",
        "test-peak-allocation"
    ));
}
