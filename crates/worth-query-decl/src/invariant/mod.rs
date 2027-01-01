//! Business invariants checked against each candidate.

mod attempt;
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
pub use follow::{EdgeDirection, Follow, FollowDecl, FollowHop, FollowPath, MAX_FOLLOW_HOPS};
pub use gate::{
    AllFollows, BranchGateDecl, Follows, Landing, LoweredGate, PolicyGate, RefMove, ReferenceScope,
    WorthGate, WorthReferenceGate,
};
pub use policy::{BranchPolicyDecl, WorthBranchPolicy};
pub use projected::{Projected, ProjectedRow};
pub use reads::{CheckReads, GateReads};
pub use rows::{Prior, Row, ScopeRows, StoredRow};
pub use rule::{RuleDecl, RuleInput, Violation, WorthInvariant};
pub use scope::{ChangedKey, ChangedRow, InvariantScope, RowsAreReadInCheck, Scope};
