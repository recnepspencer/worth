mod creation;
mod intent;

pub use creation::{WorthQueryProductBranchComponentPosture, WorthQueryProductBranchOwners};
pub use intent::WorthQueryProductBranchForkIntent;

#[deprecated(note = "Use WorthQueryProductBranchOwners for branch ownership declarations")]
pub type WorthQueryProductBranchComponents = WorthQueryProductBranchOwners;
