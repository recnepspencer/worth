//! The consumer declaration facade: everything an application stores,
//! derives and accepts, declared in typed Rust and lowered to one
//! [`lowering::SchemaDescriptor`] per row shape.
//!
//! Derive `WorthEntity`, `WorthRelation`, `WorthRecord`, `WorthAction`,
//! `WorthIndex`, `WorthReduction`, `WorthFold`, `WorthPolicy`
//! or attach `#[listing]`, `#[rule]`, `#[invariant]`, `#[gate]` (and `#[worth_query_host::settle]`,
//! `::question`, `::approval_case`, `::admit`), then assemble them in one flat
//! [`worth_program!`] `declare: [...]` list with a typed [`BranchAuthorization`].
//!
//! ```
//! use worth_query_decl::{BoundedString, BranchAuthorization, Counter, EntityRef, worth_program};
//! use worth_query_decl::{ProgramDecl, RebacPolicy, WorthAction, WorthEntity};
//! #[derive(WorthEntity)]
//! #[worth(name = "acme.owner")]
//! pub struct Owner { pub name: BoundedString<64> }
//! #[derive(WorthEntity)]
//! #[worth(name = "acme.account", unique(owner, code))]
//! pub struct Account { #[worth(weak_ref = "original holder")] pub owner: EntityRef<Owner>, pub code: BoundedString<16>, pub balance: Counter }
//! #[derive(WorthAction)]
//! #[worth(name = "acme.open", writes(Account))]
//! pub struct Open { pub owner: EntityRef<Owner>, pub code: BoundedString<16> }
//! worth_program! {
//!     pub struct Acme;
//!     name: "acme.ledger",
//!     declare: [Owner, Account, Open],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
//! }
//! let program = ProgramDecl::of::<Acme>()?;
//! assert_eq!(program.schema("acme.account").map(|s| s.fields().len()), Some(3));
//! assert_eq!(Account::BALANCE.name(), "balance");
//! # Ok::<(), worth_query_decl::Error>(())
//! ```
//!
//! Typed keys round-trip through the admitted binary codec.
//!
//! ```
//! use worth_query_decl::WorthKey;
//! #[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
//! #[worth(name = "ledger.number", version = 1, life = owner)]
//! struct Number(u64);
//! let bytes = Number(9).encode_key()?;
//! assert_eq!(Number::decode_key(&bytes)?, Number(9));
//! # Ok::<(), worth_query_decl::Error>(())
//! ```
#![forbid(unsafe_code)]

// Cargo shares this mount with every kernel. A standalone Verus root
// mounts the same file itself.
#[macro_use]
#[path = "../../../tools/verus/verus_macros.rs"]
mod verus_macros;

extern crate self as worth_query_decl;

mod answer;
mod authz;
mod decl;
mod error;
mod field;
mod filter;
mod fold;
mod group;
mod handles;
mod invariant;
mod kernel;
mod key;
mod made;
pub use made::{CanonicalDecode, CanonicalEncode, Made};
mod names;
mod naming;
mod observed;
mod parts;
mod pending;
mod probe;
mod program;
mod reduction;
mod refusal;
mod row;
mod summary;
mod verdict;

#[doc(hidden)]
pub mod __macro;
/// Platform lowering, descriptors, and trait plumbing. Applications author declarations at the root.
pub mod lowering;

/// Explicit schemes for writers that manage their own lineage.
pub mod advanced_naming {
    pub use worth_macros::{WorthNameDiscriminator, WorthNameRole, WorthNamingScheme};
}

// --- Declaration & rule macros ---
pub use worth_macros::{
    entity, gate, invariant, listing, part, question, read, relation, role, rule, settle_inputs,
    view, worth_part, worth_program, ProducerRefusal, WorthAbilities, WorthAction,
    WorthApprovalCase, WorthBinaryValue, WorthBoundInvariant, WorthBoundRule, WorthBranch,
    WorthComponents, WorthEffect, WorthEntity, WorthFold, WorthGroup, WorthIndex, WorthKey,
    WorthObservedChannel, WorthOutput, WorthPairProducer, WorthPathProducer, WorthPolicy,
    WorthProducer, WorthQuestion, WorthReach, WorthRecord, WorthReduction, WorthReferenceGate,
    WorthRelation, WorthScalar, WorthSettledRow, WorthShared,
};

// --- Field & value types (18) ---
pub use decl::Answer;
pub use field::{
    BlobField, BoundedString, BoundedVec, Counter, FormulaField, InlineBytes, Label, NameStanding,
    SpatialBox,
};
pub use program::Detailed;
pub use worth_value::{BigInt, CanonicalF64, CivilDate, Decimal, ExactSum, SecretField, Timestamp};

// --- Typed handles (5) ---
pub use answer::EvidenceRef;
pub use decl::NamedRef;
pub use handles::{EntityRef, Principal};
pub use pending::FollowRef;
pub use worth_id::EntityId;

// --- Authorization & program (16) ---
pub use authz::{BranchAuthorization, Hop, PathRule, RebacPolicy};
pub use program::{ProgramDecl, WorthProgram};
pub use worth_authz::{
    Ability, ApprovalClause, AuthChallengePolicy, BranchProtection, PublicationEdit, PurposeId,
    QuorumExpr, Rights, RuleId,
};
pub use worth_id::ScopeKey;

// --- Outcomes, rules, traits & error (14; 13 unique names + WorthBinaryValue trait) ---
pub use decl::{WorthEmptyAction, WorthExtractor};
pub use error::Error;
pub use invariant::{FollowPath, Landing, RefMove, Scope, ScopeRows, Violation};
pub use reduction::ReductionLeaf;
pub use verdict::Verdict;
pub use worth_expr::ExpressionProfile;
pub use worth_value::{WorthBinaryValue, WorthSummary};
