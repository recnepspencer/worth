//! Business invariants checked against each candidate.

mod bound;
mod changes;
mod follow;
mod gate;
mod policy;
mod projected;
mod reads;
mod rows;
mod rule;
mod scope;

pub use bound::{RuleBinding, RuleCheck, WorthBoundChangeRule, WorthBoundInvariant};
pub use changes::{Delta, LinkChange, LinkDelta, RuleChanges, Watch, WorthRule};
pub use follow::{Follow, FollowDecl, FollowDirection, FollowHop, FollowPath, MAX_FOLLOW_HOPS};
pub use gate::{BranchGateDecl, Landing, LandingMove, LoweredGate, WorthGate};
pub use policy::{BranchPolicyDecl, WorthBranchPolicy};
pub use projected::{Projected, ProjectedRow};
pub use reads::{GateReads, IndexProbe};
pub use rows::{Prior, Row, ScopeRows, StoredRow};
pub use rule::{RuleDecl, RuleInput, Violation, WorthInvariant};
pub use scope::{ChangedKey, KeyChange, RowsAreReadInCheck, Scope, ScopeSelect};
