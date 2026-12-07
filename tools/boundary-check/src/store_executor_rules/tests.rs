use super::*;

const STORE: &str = "workspaces/s/crates/store";
const SEAL_PATH: &str = "tools/boundary-check/config/store-executor-seal.toml";

fn seal(residual: &str, allowed: &str) -> String {
    format!(
        "[signal]\nmanifest = '{STORE}/Cargo.toml'\ndependency = 'sig'\nsource_root = '{STORE}/src'\nresidual_sources = [{residual}]\n\n[try_lock]\nroot = 'workspaces/s/crates'\nsealed_roots = ['{STORE}/src/executor']\n{allowed}"
    )
}

fn input(seal: &str, files: &[(&str, &str)]) -> Inputs {
    let manifest = format!("{STORE}/Cargo.toml");
    let mut all = vec![
        (SEAL_PATH, seal),
        (manifest.as_str(), "[package]\nname='store'\n"),
    ];
    all.extend_from_slice(files);
    Inputs::fixture(&all, "")
}

fn subjects(input: &Inputs) -> Vec<String> {
    check(input)
        .into_iter()
        .map(|found| found.subject)
        .collect()
}

#[test]
fn an_unallowed_try_lock_is_refused_and_one_in_a_comment_or_string_is_not() {
    let seal = seal("", "");
    let refused = format!("{STORE}/src/fresh.rs");
    let ignored = format!("{STORE}/src/prose.rs");
    let input = input(
        &seal,
        &[
            (&refused, "fn f(m: &M) { let _ = m.try_lock(); }"),
            (
                &ignored,
                "// m.try_lock()\nconst S: &str = \".try_lock()\";",
            ),
        ],
    );
    let found = check(&input);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].subject, refused);
    assert_eq!(found[0].code, Code::StoreExecutor);
    assert!(found[0].message.contains("exceed the 0 allowed"));
}

#[test]
fn an_allowance_pins_its_exact_count_and_only_shrinks() {
    let legacy = format!("{STORE}/src/legacy.rs");
    let allowed = format!("[[try_lock.allowed]]\npath = '{legacy}'\ncount = 2\n");
    let seal = seal("", &allowed);
    let two = "fn f(m: &M) { m.try_lock(); m.try_lock(); }";
    assert!(subjects(&input(&seal, &[(&legacy, two)])).is_empty());
    let three = "fn f(m: &M) { m.try_lock(); m.try_lock(); m.try_lock(); }";
    assert_eq!(
        subjects(&input(&seal, &[(&legacy, three)])),
        [legacy.clone()]
    );
    let one = check(&input(&seal, &[(&legacy, "fn f(m: &M) { m.try_lock(); }")]));
    assert!(one[0].message.contains("shrink the allowance"));
    let gone = check(&input(&seal, &[]));
    assert!(gone[0].message.contains("no longer exists"));
}

#[test]
fn the_executor_can_never_be_allowed_a_try_lock() {
    let gate = format!("{STORE}/src/executor/gate.rs");
    let allowed = format!("[[try_lock.allowed]]\npath = '{gate}'\ncount = 1\n");
    let found = subjects(&input(
        &seal("", &allowed),
        &[(&gate, "fn f(m: &M) { m.try_lock(); }")],
    ));
    assert_eq!(found, [gate.clone(), gate]);
}

#[test]
fn signal_may_be_named_only_by_residual_sources_and_the_edge_dies_with_them() {
    let residual = format!("{STORE}/src/overlay.rs");
    let other = format!("{STORE}/src/work.rs");
    let listed = format!("'{residual}'");
    let names = "use worth_signal::facade::Page;";
    assert!(subjects(&input(&seal(&listed, ""), &[(&residual, names)])).is_empty());
    assert_eq!(
        subjects(&input(
            &seal(&listed, ""),
            &[(&residual, names), (&other, names)]
        )),
        [other]
    );
    assert_eq!(
        subjects(&input(&seal(&listed, ""), &[(&residual, "fn page() {}")])),
        [residual]
    );
    let manifest = format!("{STORE}/Cargo.toml");
    let mut depends = input(&seal("", ""), &[]);
    depends.manifests.insert(
        manifest.clone(),
        toml::from_str("[package]\nname='store'\n[dependencies]\nsig = '1'\n").unwrap(),
    );
    assert_eq!(subjects(&depends), [manifest]);
}

#[test]
fn a_residual_source_that_was_deleted_moved_or_lies_outside_the_root_fails_the_seal() {
    let residual = format!("{STORE}/src/overlay.rs");
    let moved = format!("{STORE}/src/moved/overlay.rs");
    let outside = "workspaces/s/crates/other/src/overlay.rs".to_owned();
    let listed = format!("'{residual}', '{outside}'");
    let names = "use worth_signal::facade::Page;";
    let found = check(&input(
        &seal(&listed, ""),
        &[(&moved, names), (&outside, names)],
    ));
    let mut subjects: Vec<_> = found.iter().map(|found| found.subject.clone()).collect();
    subjects.sort();
    let mut expected = vec![moved, residual, outside];
    expected.sort();
    assert_eq!(subjects, expected);
    assert!(found.iter().all(|found| found.code == Code::StoreExecutor));
    assert_eq!(
        found
            .iter()
            .filter(|found| found.message.contains("not a Rust source under"))
            .count(),
        2,
        "the deleted entry and the one outside the root are both refused"
    );
}

#[test]
fn a_duplicate_try_lock_allowance_fails_the_seal() {
    let legacy = format!("{STORE}/src/legacy.rs");
    let entry = format!("[[try_lock.allowed]]\npath = '{legacy}'\ncount = 1\n");
    let seal = seal("", &format!("{entry}\n{entry}"));
    let found = check(&input(&seal, &[(&legacy, "fn f(m: &M) { m.try_lock(); }")]));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].subject, legacy);
    assert!(found[0].message.contains("more than once"));
}
