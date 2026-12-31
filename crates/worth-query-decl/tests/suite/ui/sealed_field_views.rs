use worth_query_decl::{BoundedString, lowering::SecretEnvelope, SecretField, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

// A secret is sealed already: marking it sensitive would view it as
// `Disclosed<T>` and lose its seal.
#[derive(WorthEntity)]
#[worth(name = "acme.vault")]
pub struct Vault {
    #[worth(sensitive)]
    pub pin: SecretField<BoundedString<16>>,
}

// An entity's secret field is read as `SecretField<T>`, so its view can
// say what the plaintext is; the write-side envelope has no view.
#[derive(WorthEntity)]
#[worth(name = "acme.safe")]
pub struct Safe {
    pub pin: SecretEnvelope,
}

fn main() {}
