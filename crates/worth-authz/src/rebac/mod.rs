//! Relationship-based authorization: who reaches which grants.

mod abilities;
mod access;
mod authorizer;
mod decision;
mod delegation;
mod early_exit;
mod inherited;
mod path;
mod path_walk;
mod policy;
mod tally;
mod traversal;

pub(crate) use abilities::AbilityTable;
pub use access::Access;
pub use authorizer::{Audience, Authorizer};
pub use decision::{Decision, DenialReason, PartitionAccess};
pub use delegation::{DelegationFault, MAX_DELEGATION_DEPTH};
pub use path::{Comparison, Hop, HopDirection, HopPredicate, PathEffect, PathRule};
pub use policy::{RebacPolicy, DEFAULT_TRAVERSAL_BUDGET};
