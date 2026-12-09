//! Relationship-based authorization: who reaches which grants.

mod access;
mod authorizer;
mod decision;
mod early_exit;
mod inherited;
mod policy;
mod tally;
mod traversal;

pub use access::Access;
pub use authorizer::{Audience, Authorizer};
pub use decision::{Decision, DenialReason, PartitionAccess};
pub use policy::{RebacPolicy, DEFAULT_TRAVERSAL_BUDGET};
