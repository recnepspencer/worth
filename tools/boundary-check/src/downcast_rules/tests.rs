use super::*;

const SOURCE: &str = "workspaces/worth-query/crates/worth-query-example/src/lib.rs";
const SAFE: &str = "fn read(v: &dyn Any) { v.downcast_ref::<Value>().ok_or(Denial::Type); }";

fn allowance(site: &Site<'_>) -> Allowlist {
    Allowlist::parse(&format!(
        "[[sites]]\npath = {:?}\nsite = {:?}\nowner = 'example'\nreason = 'heterogeneous registry'\n",
        site.path, site.identity,
    ))
    .unwrap()
}

#[test]
fn new_runtime_cast_is_refused() {
    let sites = site::scan(SOURCE, SAFE, &[]);
    let empty = Allowlist::parse("sites = []").unwrap();
    assert_eq!(empty.check(&sites).len(), 1);
    assert_eq!(allowance(&sites[0]).regressions(&empty).len(), 1);
}

#[test]
fn recorded_fallible_cast_passes_and_resolved_debt_can_be_removed() {
    let sites = site::scan(SOURCE, SAFE, &[]);
    let recorded = allowance(&sites[0]);
    assert!(recorded.check(&sites).is_empty());
    assert_eq!(recorded.check(&[]).len(), 1);
    assert!(Allowlist::parse("sites = []")
        .unwrap()
        .regressions(&recorded)
        .is_empty());
}

#[test]
fn panic_is_refused_even_when_the_cast_is_recorded() {
    let safe = site::scan(SOURCE, SAFE, &[]);
    let recorded = allowance(&safe[0]);
    for chain in [
        ".expect(\"wrong\")",
        "\n.unwrap()",
        ".ok()\n.expect(\"wrong\")",
        ".unwrap_or_else(|_| panic!(\"wrong\"))",
    ] {
        let source = format!("fn read(v: &dyn Any) {{ v.downcast_ref::<Value>(){chain}; }}");
        let sites = site::scan(SOURCE, &source, &[]);
        let findings = recorded.check(&sites);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("followed by"));
    }
}

#[test]
fn test_modules_and_court_doors_are_ignored() {
    let mut input = Inputs::fixture(&[], "");
    input.files.insert(
        SOURCE.into(),
        r#"
        #[cfg(test)]
        mod inline { fn ordinary_name() { v.downcast_ref::<Value>().unwrap(); } }
        #[cfg(test)]
        mod mounted;
        mod court_doors_for_test { fn mount() { v.downcast_ref::<Value>().unwrap(); } }
        fn mount_for_test_nested() { v.downcast_ref::<Value>().unwrap(); }
        fn production() { v.downcast_ref::<Value>().ok_or(Denial::Type); }
    "#
        .into(),
    );
    let directory = SOURCE.strip_suffix("lib.rs").unwrap();
    input
        .files
        .insert(format!("{directory}mounted.rs"), SAFE.into());
    input
        .files
        .insert(format!("{directory}courts_for_test.rs"), SAFE.into());
    for package in [
        "worth-query-court",
        "worth-query-court-example",
        "worth-query-example-testkit",
    ] {
        input
            .files
            .insert(format!("{QUERY}{package}/src/lib.rs"), SAFE.into());
    }
    let sites = inventory(&input);
    assert_eq!(sites.len(), 1);
    assert!(sites[0].identity.starts_with("production::"));
}

#[test]
fn grouping_keeps_a_panic_chain_but_a_call_argument_ends_it() {
    let source = r#"
        fn read(v: &dyn Any) {
            (v.downcast_ref::<Value>()).expect("wrong type");
            Some(v.downcast_ref::<Value>()).unwrap();
        }
    "#;
    let sites = site::scan(SOURCE, source, &[]);
    assert_eq!(sites.len(), 2);
    assert_eq!(sites[0].panic, Some("expect"));
    assert_eq!(sites[1].panic, None);
}
