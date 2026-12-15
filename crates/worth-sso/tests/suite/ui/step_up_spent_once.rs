use worth_query_host::{EntityId, FreshAuthIssuer, IntentDigest};
use worth_sso::{SsoStepUpAuthenticator, StepUpAssertion};

// Proving spends the assertion: it cannot answer a second intent.
fn twice(
    assertion: StepUpAssertion,
    issuer: &FreshAuthIssuer<SsoStepUpAuthenticator>,
    who: EntityId,
) {
    let first = assertion.prove(issuer, who, IntentDigest::new([1; 32]), []);
    let second = assertion.prove(issuer, who, IntentDigest::new([2; 32]), []);
    let _ = (first, second);
}

fn main() {
    let _ = twice;
}
