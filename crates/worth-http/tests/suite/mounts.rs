#[test]
fn only_declared_actions_and_queries_mount() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/declared.rs");
    cases.compile_fail("tests/suite/ui/foreign.rs");
    cases.compile_fail("tests/suite/ui/mismatched_codec.rs");
}
