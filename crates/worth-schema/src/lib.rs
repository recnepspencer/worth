//! Declarations shared by schema installation and evaluation.
//!
//! ```
//! use worth_authz::FieldPolicy;
//! use worth_id::{SchemaAspectId, TableId};
//! use worth_schema::{AspectDecl, IndexDecl, PartitionRule};
//!
//! let orders = TableId::new(1);
//! let customer = SchemaAspectId::new(2);
//! let field = AspectDecl::field(customer, orders, FieldPolicy::Open).isolated();
//! let index = IndexDecl::Ordered { aspect: customer, field: 0 };
//! assert_eq!(field.partition(), PartitionRule::Isolated);
//! assert_eq!(index.aspect(), field.id());
//! ```

#![forbid(unsafe_code)]

mod aspect;
mod authority;
mod derived;
mod disclosure;
mod error;
mod gate;
mod group;
mod index;
mod invariant;
mod manual;
mod naming;
mod policy;
mod predicate;
mod relation;
mod rollout;
mod rules;

pub use aspect::{AspectDecl, MergeLaw, PartitionRule};
pub use authority::validate_authority;
pub use derived::{DerivedOutput, Order};
pub use disclosure::{ActionSubject, CoDisclosed, CoDisclosure};
pub use error::Error;
pub use gate::{CheckReads, GateDecl, GateLanding, GateReads, GateRefusal, RefMove};
pub use group::{contribution, install_group, GroupProjection};
pub use index::{validate_indexes, IndexDecl};
pub use invariant::{
    ChangeInputs, ChangedRow, FollowHop, InvariantFollow, InvariantReads, InvariantRefusal,
    InvariantScope, OwnerEdge, RowBefore, ScopedRow, MAX_FOLLOW_HOPS, MAX_FOLLOW_NODES,
};
pub use manual::{ManualField, ManualSides};
pub use naming::{validate_schemes, NamingScheme, SplitKey, SplitLabel};
pub use policy::{
    validate_policies, ApprovalDecl, ApprovalTouch, BranchPolicyDecl, PolicyGate, StandingField,
};
pub use predicate::{IndexQuery, KeyProbe};
pub use relation::{EdgeDirection, RelationDecl};
pub use rollout::{InvariantSetDigest, RolloutPosture};
pub use rules::{validate_keys, validate_shapes, UniqueDecl};
