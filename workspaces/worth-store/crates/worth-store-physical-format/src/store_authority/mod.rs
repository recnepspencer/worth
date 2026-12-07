//! Current Store authority witnesses, comparison-only authority identity and
//! the custody scopes a current authority admits.

mod current_authority;
mod current_authority_identity;
mod custody_scope;
#[cfg(test)]
mod custody_scope_tests;

pub use current_authority::{require_current_store_authority, StoreCurrentAuthorityWitness};
pub use current_authority_identity::StoreCurrentAuthorityIdentity;
pub use custody_scope::{AdmittedStoreCustodyScope, StoreCustodyScope, StoreCustodyScopeIdentity};
