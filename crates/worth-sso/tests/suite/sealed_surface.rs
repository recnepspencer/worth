#[test]
fn keys_seeds_grants_step_ups_workloads_and_the_hybrid_policy_offer_no_way_around_their_seals() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/sealed_use.rs");
    cases.compile_fail("tests/suite/ui/classical_under_hybrid_only.rs");
    cases.compile_fail("tests/suite/ui/verify_without_policy.rs");
    cases.compile_fail("tests/suite/ui/unsealed_seeds.rs");
    cases.compile_fail("tests/suite/ui/unverified_claims.rs");
    cases.compile_fail("tests/suite/ui/forged_ring.rs");
    cases.compile_fail("tests/suite/ui/grants_stay_opaque.rs");
    cases.compile_fail("tests/suite/ui/forged_fresh_proof.rs");
    cases.compile_fail("tests/suite/ui/step_up_spent_once.rs");
    cases.compile_fail("tests/suite/ui/workload_secret_credential.rs");
}
