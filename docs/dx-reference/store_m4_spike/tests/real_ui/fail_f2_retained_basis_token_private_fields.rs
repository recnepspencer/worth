// Family 2: External crates cannot hand-construct opaque RetainedBasisToken structs.
use worth_store_application::RetainedBasisToken;

pub fn forge_retained_basis_token() {
    let _tok = RetainedBasisToken { format_version: 1 };
}

fn main() {}
