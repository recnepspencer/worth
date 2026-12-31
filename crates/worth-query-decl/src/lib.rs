//! The consumer declaration facade: everything an application stores,
//! derives and accepts, declared in typed Rust and lowered to one
//! [`lowering::SchemaDescriptor`] per row shape.
//!
//! Derive `WorthEntity`, `WorthRelation` or `WorthRecord` for stored data.
//! List `WorthProducer` in `producers:` for settlement and `WorthRecipe` in
//! `recipes:` for demand. A custom `WorthQuestion` can name a subject field.
//! An action names its `WorthApprovalCase` through `approves`.
//! [`worth_program!`] lists the declarations with the program's
//! [`BranchAuthorization`]. Fields are addressed through typed handles
//! (`Account::BALANCE` is a [`FieldRef<Account, Counter>`]), so handles of
//! different tables or types never mix.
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
//!     name: "acme.ledger", entities: [Owner, Account], actions: [Open],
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
mod names;
mod naming;
mod observed;
mod parts;
mod pending;
mod program;
mod reduction;
mod refusal;
mod row;
mod summary;
mod verdict;

#[doc(hidden)]
pub mod __macro;
/// Platform lowering and registration. Applications author declarations at the root.
pub mod lowering;

pub use answer::{AnswerRef, Computed, EvidenceRef, Person, QuestionOf, WorthAnswer};
pub use decl::{
    Answer, ApprovalRule, ApprovalTrigger, Approves, EffectPosture, EntityDecl, JobRun, Latest,
    NamedRef, Read, Reviewed, TopologicalRank, WorthAbilities, WorthAction, WorthApprovalCase,
    WorthAspect, WorthBranch, WorthEffect, WorthEmptyAction, WorthEntity, WorthExtractor,
    WorthIndex, WorthNamingScheme, WorthOwned, WorthPrincipal, WorthProducer, WorthProjection,
    WorthQuery, WorthQuestion, WorthReach, WorthRecipe, WorthRecord, WorthRelation, WorthShared,
    WorthSubject, Writes,
};
pub use error::Error;
pub use field::{
    BlobField, BoundedString, BoundedVec, Counter, DeltaSum, FieldShape, FieldType, FormulaField,
    InlineBytes, Label, NameStanding, SetField, SpatialBox,
};
pub use fold::WorthFold;
pub use group::{ComponentRef, GroupKey, GroupRef, WorthComponents, WorthGroup};
pub use handles::{EntityRef, IndexRef, Principal, RelationId, RelationRef};
pub use invariant::{
    BranchGateDecl, BranchPolicyDecl, ChangedKey, Delta, EdgeDirection, Follow, FollowPath,
    IndexProbe, InvariantScope, Landing, LinkChange, LinkDelta, Prior, Projected, ProjectedRow,
    RefMove, Row, RuleChanges, RuleDecl, Scope, ScopeRows, Violation, Watch, WorthBoundChangeRule,
    WorthBoundInvariant, WorthBranchPolicy, WorthGate, WorthInvariant, WorthReferenceGate,
    WorthRule,
};
pub use key::WorthKey;
pub use naming::{WorthNameDiscriminator, WorthNameRole};
pub use observed::WorthObservedChannel;
pub use parts::{FamilyAnswer, FamilyPart, Packed, PartKey, PartLayout};
pub use pending::{Endpoint, New, Slot, Target};
pub use program::{
    Action, Contains, Declares, Detailed, Direction, Effect, Entity, Fold, Index, Naming, NoDetail,
    Observed, PairProducer, PathProducer, Producer, ProgramDecl, Query, Reach, Record, Reduction,
    Relation, Rule, Settled, SettledProducer, SettledRef, SubjectRef, WorthCheck,
    WorthPairProducer, WorthPart, WorthPathProducer, WorthProgram, WorthReadSet, WorthSettledRow,
};
pub use reduction::{ReductionLeaf, WorthReduction};
pub use refusal::{NoRefusal, ProducerRefusal};
pub use row::{Disclosed, FieldRef, Seal, Sealed, Shown, WorthRow};
pub use summary::validate_summary;
pub use verdict::{CheckVerdict, Verdict};
pub use worth_authz::{
    Ability, AbilityId, ApprovalClause, AuthChallengePolicy, AuthorSet, BranchAuthorization,
    BranchProtection, Bypass, Comparison, FieldPolicy, Hop, HopPredicate, PathEffect, PathRule,
    PublicationEdit, PublicationEdits, PurposeId, QuorumExpr, RebacPolicy, RefOrigin, RelationKind,
    Rights, RowFilter, RowOrder, RuleId, SortDirection,
};
pub use worth_expr::ExpressionProfile;
pub use worth_id::{CommitSeq, Derivation, EntityId, ScopeKey, TableId};
pub use worth_macros::{
    worth_part, worth_program, ProducerRefusal, WorthAbilities, WorthAction, WorthApprovalCase,
    WorthBinaryValue, WorthBranch, WorthComponents, WorthEntity, WorthFold, WorthGroup, WorthKey,
    WorthManagedIndex, WorthMultikeyIndex, WorthNameDiscriminator, WorthNameRole,
    WorthNamingScheme, WorthObservedChannel, WorthPairProducer, WorthPathProducer, WorthProducer,
    WorthProjection, WorthQuery, WorthQuestion, WorthReach, WorthReads, WorthRecipe, WorthRecord,
    WorthReduction, WorthReferenceGate, WorthRelation, WorthSettledRow,
};
pub use worth_value::{
    decode_admitted, encode_column, BigInt, BlobRef, CanonicalF32, CanonicalF64, CivilDate,
    Decimal, DecodeBudget, Error as ValueError, ExactSum, FoldLaw, Footprint, PersistentNameId,
    Reduced, SecretField, Timestamp, Value, ValueKind, WorthBinaryValue, WorthSummary,
};

/// The largest column value: a [`WorthBinaryValue`] whose minimum encoding
/// exceeds it does not build.
pub const MAX_COLUMN_BYTES: usize = worth_value::RawBytes::MAXIMUM_LENGTH;
