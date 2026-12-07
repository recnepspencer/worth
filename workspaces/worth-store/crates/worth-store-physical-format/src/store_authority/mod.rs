//! Current Store authority witnesses and comparison-only authority identity.

mod current_authority;
mod current_authority_identity;

pub use current_authority::{require_current_store_authority, StoreCurrentAuthorityWitness};
pub use current_authority_identity::StoreCurrentAuthorityIdentity;
