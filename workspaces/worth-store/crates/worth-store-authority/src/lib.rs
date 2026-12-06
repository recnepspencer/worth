#![forbid(unsafe_code)]

mod current_authority;
mod current_authority_identity;

pub use current_authority::{
    require_current_physical_authority, require_current_store_authority,
    StoreCurrentAuthorityWitness, StoreCurrentPhysicalAuthorityWitness,
};
pub use current_authority_identity::StoreCurrentAuthorityIdentity;
