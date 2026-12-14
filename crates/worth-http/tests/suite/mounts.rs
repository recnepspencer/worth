#[test]
fn only_declared_operations_mount_and_protocol_handlers_get_no_session() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/declared.rs");
    cases.compile_fail("tests/suite/ui/foreign.rs");
    cases.compile_fail("tests/suite/ui/mismatched_codec.rs");
    cases.compile_fail("tests/suite/ui/protocol_session.rs");
}
