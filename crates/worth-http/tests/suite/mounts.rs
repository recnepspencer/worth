#[test]
fn only_declared_actions_and_queries_mount() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/declared.rs");
    cases.compile_fail("tests/suite/ui/foreign.rs");
    cases.compile_fail("tests/suite/ui/mismatched_codec.rs");
}

#[test]
fn a_protocol_handler_cannot_ask_for_a_session() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/declared.rs");
    cases.compile_fail("tests/suite/ui/protocol_session.rs");
}
