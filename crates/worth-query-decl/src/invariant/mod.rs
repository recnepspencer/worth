//! Business invariants checked against each candidate.

mod follow;
mod gate;
mod policy;
mod rows;
mod rule;
mod scope;

pub use follow::{Follow, FollowDecl, FollowDirection};
pub use gate::{BranchGateDecl, Landing, LandingMove, LoweredGate, WorthGate};
pub use policy::{ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy};
pub use rows::{Row, ScopeRows, StoredRow};
pub use rule::{RuleDecl, Violation, WorthInvariant};
pub use scope::{ChangedKey, KeyChange, RowsAreReadInCheck, Scope, ScopeSelect};
