//! The consumer declaration facade: everything an application stores,
//! derives and accepts, declared in typed Rust and lowered to one
//! [`SchemaDescriptor`] per row shape.
//!
//! Derives declare entities, records and relations ([`WorthSchema`],
//! [`WorthRecord`]), actions, queries, producers, indexes, naming roles and
//! schemes, domain abilities, branch protection rules and atomic binary
//! values; [`worth_program!`] lists them with the program's
//! [`BranchAuthorization`]. Fields are addressed through typed handles
//! (`Account::BALANCE` is a [`FieldRef<Account, Counter>`]), so handles of
//! different tables or types never mix.
//!
//! ```
//! use worth_query_decl::{BoundedString, BranchAuthorization, Counter, EntityRef, worth_program};
//! use worth_query_decl::{ProgramDecl, RebacPolicy, WorthAction, WorthSchema};
//! #[derive(WorthSchema)]
//! #[worth(entity = "acme.owner")]
//! pub struct Owner { pub name: BoundedString<64> }
//! #[derive(WorthSchema)]
//! #[worth(entity = "acme.account", unique(owner, code))]
//! pub struct Account { #[worth(weak_ref = "original holder")] pub owner: EntityRef<Owner>, pub code: BoundedString<16>, pub balance: Counter }
//! #[derive(WorthAction)]
//! #[worth(action = "acme.open", writes(Account))]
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
//! #[worth(key = "ledger.number", version = 1, life = owner)]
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
pub use answer::{
    AnswerOrigin, AnswerRef, ByJob, Computed, EvidenceRef, JobAnswered, Person, QuestionOf,
    RefusalOf, WorthAnswer,
};
mod decl;
mod error;
mod field;
mod filter;
mod fold;
pub use fold::{FoldDecl, FoldRegistry, FoldSubject, ReaderFold, ReleasedFold, WorthFold};
mod group;
pub use decl::{ComponentDecl, ComponentJoin, GroupDecl, WorthSubject};
pub use group::{
    ComponentEnd, ComponentRef, GroupField, GroupKey, GroupRef, MemberAddress, WorthComponents,
    WorthGroup,
};
mod handles;
mod invariant;
mod kernel;
mod key;
mod names;
mod naming;
mod observed;
mod parts;
pub use parts::{FamilyAnswer, FamilyPart, Packed, PartKey, PartLayout, Unpacked};
mod pending;
mod program;
mod refusal;
pub use refusal::{NoRefusal, ProducerRefusal};
mod row;
mod verdict;
pub use verdict::{CheckVerdict, Verdict};
mod reduction;
pub use decl::ReductionDecl;
pub use program::{SubjectAddress, SubjectRef};
pub use reduction::{ReductionLeaf, ReductionRegistry, WorthReduction};
mod summary;
pub use summary::validate_summary;

pub use decl::{
    __Emission, admit_written, reads_itself, AbilitySetDecl, ActionDecl, ActionWrite, AdmitsReader,
    AllOpen, Answer, ApprovalCase, ApprovalRule, ApprovalTrigger, Approves, Authored,
    BranchPattern, BranchRead, BranchRuleDecl, ClassChild, ClassifiedInputs, Composes,
    DisclosedWith, EffectDecl, EffectPosture, Emits, Emitted, EntityDecl, Expiring, ExtractFn,
    ExtractorDecl, Formula, FormulaCause, FormulaRead, FormulaRefusal, IdentifiableRelation,
    IndexDecl, IndexKind, JobRun, KeyDecl, KeyLife, Latest, LinkedInput, ManualCondition,
    MemoFootprint, NameField, NamedRef, OneOfDecl, Openness, OrderDecl, Owned, OwnerDecl,
    ParamDecl, ParamOp, Permanent, PlatformRecord, ProducerDecl, ProducerRef, QueryAuthority,
    QueryDecl, QueryParam, RankOrder, ReachDecl, Read, Reads, RecordAccess, RecordDecl,
    RecordExpiry, RecordPlacement, RelationDecl, Reproducibility, Reviewed, RowScope, SharedDecl,
    SplitsWith, TopologicalRank, UniqueDecl, WorthAbilities, WorthAction, WorthAspect, WorthBranch,
    WorthEffect, WorthEntity, WorthExtractor, WorthIndex, WorthLink, WorthNamingScheme, WorthOwned,
    WorthPrincipal, WorthProducer, WorthProjection, WorthQuery, WorthQuestion, WorthReach,
    WorthRecipe, WorthRecord, WorthRelation, WorthShared, WritableField, Writes, WritesField,
};
pub use error::Error;
pub use field::{
    __DerivedFallback, __DerivedFieldMarker, __DerivedKind, __DerivedLayout, __DerivedProbe,
    __DerivedSlot, __DerivedValue, decode_atomic, encode_atomic, AdmittedIn, BlobField, BlobSlot,
    BoundedString, BoundedVec, Counter, DeltaSum, ElementKeys, FieldShape, FieldType, FormulaField,
    InlineBytes, Label, MultikeyField, NameStanding, Ordinary, Profile, SecretSlot, SetField,
    SetMembers, SpatialBox, StoredField, Structural, Summand,
};
pub use handles::{EntityRef, IndexRef, Principal, RelationId, RelationRef};
pub use invariant::{
    BranchGateDecl, BranchPolicyDecl, ChangedKey, ChangedRow, CheckReads, Delta, EdgeDirection,
    Follow, FollowDecl, FollowHop, FollowPath, GateReads, IndexProbe, InvariantScope, Landing,
    LinkChange, LinkDelta, LoweredGate, Prior, Projected, ProjectedRow, RefMove, Row,
    RowsAreReadInCheck, RuleBinding, RuleChanges, RuleCheck, RuleDecl, RuleInput, Scope, ScopeRows,
    StoredRow, Violation, Watch, WorthBoundChangeRule, WorthBoundInvariant, WorthBranchPolicy,
    WorthGate, WorthInvariant, WorthReferenceGate, WorthRule, MAX_FOLLOW_HOPS,
};
pub use key::{__KeyRecord, KeyPart, WorthKey};
pub use names::name_digest;
pub use naming::{NamingSchemeDecl, SplitRule, WorthNameDiscriminator, WorthNameRole};
pub use observed::{ObservedChannelDecl, WorthObservedChannel};
pub use pending::{
    __LinkField, __LowerRow, __unbound, EmittedEntity, Endpoint, KeyReach, New, OwnerKeyed,
    PendingRow, PendingValue, RowSink, Slot, SubjectKeyed, Target, UnboundRelation,
};
pub use program::{
    __Used, __UsedQuestion, Action, Behind, Contains, Declares, Departures, DetailOf,
    DetailPayload, DetailRefusalOf, Detailed, Direction, Disputes, EarlierPresence, Effect, EndRef,
    Entity, EvaluatesField, FaceOf, Fold, Includes, Index, IndexListing, JoinEnd, ListedIn,
    ListedOrder, Listing, Member, Naming, NoDetail, Observed, OpenOf, PairDecl, PairProducer,
    PartAt, PathDecl, PathProducer, Place, Probes, ProbesEarlier, Producer, ProgramDecl,
    ProgramParts, ProgramScope, Query, QueryAccess, QueryAccessPlan, QueryBound, QuerySource,
    Ranked, Reach, Reaches, ReadAt, ReadSlot, ReadsDeparting, ReadsEarlierField, ReadsField,
    ReadsFold, ReadsIncoming, ReadsLinked, ReadsNames, ReadsOutgoing, ReadsPredecessor,
    ReadsPresence, ReadsReduction, Record, Reduction, Relation, RowWriter, Rule, Scalar, ScopeKind,
    Settled, SettledDecl, SettledKey, SettledProducer, SettledRef, Shares, Targets, Uses,
    UsesEarlier, ValueRange, WitnessFields, WitnessedProducer, WorthCheck, WorthPairProducer,
    WorthPart, WorthPathProducer, WorthProgram, WorthReadSet, WorthSettledRow,
};
pub use row::{
    disclosed_slot, Disclosed, FieldDecl, FieldId, FieldRef, OnBroken, RowSlots, Seal, Sealed,
    Shown, ViewSlots, WorthRow,
};
pub use worth_expr::ExpressionProfile;

pub use worth_authz::{
    Ability, AbilityId, ApprovalClause, AuthChallengePolicy, AuthorSet, BranchAuthorization,
    BranchPolicyId, BranchProtection, Bypass, Comparison, DisclosedField, FieldPolicy, GateId, Hop,
    HopPredicate, PathEffect, PathRule, PublicationEdit, PublicationEdits, PurposeId, QuorumExpr,
    RebacPolicy, RefOrigin, RelationKind, Rights, RowFilter, RowOrder, RuleId, SortDirection,
};
pub use worth_id::{BranchMergePair, CommitSeq, Derivation, EntityId, ScopeKey, TableId};
pub use worth_macros::{
    worth_part, worth_program, ProducerRefusal, WorthAbilities, WorthAction, WorthBinaryValue,
    WorthBranch, WorthComponents, WorthFold, WorthGroup, WorthKey, WorthManagedIndex,
    WorthMultikeyIndex, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme,
    WorthObservedChannel, WorthPairProducer, WorthPathProducer, WorthProducer, WorthProjection,
    WorthQuery, WorthReach, WorthReads, WorthRecord, WorthReduction, WorthReferenceGate,
    WorthSchema, WorthSettledRow,
};
/// The refusal of a column or key codec, as [`WorthBinaryValue`] impls name it.
pub use worth_value::Error as ValueError;
pub use worth_value::{
    decode_admitted, decode_evolved, decode_key, encode_column, encode_key, summary_wire_bound,
    BigInt, BlobRef, CanonicalF32, CanonicalF64, CivilDate, ColumnReader, ColumnWriter, Decimal,
    DecodeBudget, DeleteRule, ExactSum, FoldDisclosure, FoldLaw, FoldMode, FoldTypes, Footprint,
    GraphLaw, KeyReader, KeyWriter, MergeLaw, OpaqueLayout, OrderedKey, PersistentNameId,
    RankedFootprint, Reduced, References, SchemaDescriptor, SecretEnvelope, SecretField, Timestamp,
    TypeFingerprint, Value, ValueKind, WorthBinaryValue, WorthSummary,
};

/// The largest column value: a [`WorthBinaryValue`] whose minimum encoding
/// exceeds it does not build.
pub const MAX_COLUMN_BYTES: usize = worth_value::RawBytes::MAXIMUM_LENGTH;
