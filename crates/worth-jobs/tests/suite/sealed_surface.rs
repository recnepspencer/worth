#[test]
fn leases_and_admissions_offer_no_way_around_their_seals() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/forged_token.rs");
    cases.compile_fail("tests/suite/ui/unverified_lease.rs");
    cases.compile_fail("tests/suite/ui/undeclared_admission.rs");
    cases.compile_fail("tests/suite/ui/plugin_session_escape.rs");
}
