use worth_query_host::FreshAuthProof;
use worth_sso::{StepUpAssertion, StepUpCredential};

// The credential the step-up authenticator verifies comes only from
// `StepUpAssertion::prove`, and a proof only from an installed issuer.
fn credential(assertion: StepUpAssertion) -> StepUpCredential {
    StepUpCredential(assertion)
}

fn proof() -> FreshAuthProof {
    FreshAuthProof::default()
}

fn main() {
    let _ = (credential, proof);
}
