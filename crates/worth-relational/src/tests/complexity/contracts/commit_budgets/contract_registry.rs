use super::*;

#[test]
fn every_complexity_contract_proof_names_a_registered_test() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .output()
        .expect("list this exact test executable's registered proofs");
    assert!(output.status.success());
    let listing = String::from_utf8(output.stdout).unwrap();
    let registered = listing
        .lines()
        .filter_map(|line| line.strip_suffix(": test"))
        .collect::<std::collections::BTreeSet<_>>();
    let runtime = runtime_with_test_schema();
    for contract in runtime.performance_access().contracts() {
        assert!(
            !contract.proof_tests.is_empty(),
            "{} has no proof",
            contract.id
        );
        // The complexity CI lane checks extracted proofs against their owner binaries.
        for proof in contract
            .proof_tests
            .iter()
            .filter(|name| !name.starts_with("internal_port::"))
        {
            assert!(
                registered.contains(proof),
                "{} cites missing test {proof}",
                contract.id
            );
        }
    }
}
