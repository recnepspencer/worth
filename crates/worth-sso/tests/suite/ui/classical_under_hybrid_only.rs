use worth_sso::{InteropAlg, TokenPolicy};

fn main() {
    let _ = TokenPolicy::HybridPqOnly(&[InteropAlg::EdDsa]);
    let _ = TokenPolicy::InteropAllowed(&[InteropAlg::Unsigned]);
}
