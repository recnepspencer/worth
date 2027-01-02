//! Platform descriptors, registration, trait plumbing, and schema lowering.
//! Zero overlap with the `worth_query_decl` root facade.

pub use crate::answer::{
    AnswerOrigin, AnswerRef, ByJob, Computed, JobAnswered, Person, QuestionOf, RefusalOf,
    WorthAnswer,
};
pub use crate::authz::{field_aspect_id, HopValue};
pub use crate::decl::{
    admit_written, reads_itself, AbilitySetDecl, ActionDecl, ActionWrite, ActionWritten,
    AdmitsReader, AllOpen, ApprovalRule, ApprovalTrigger, Authored, AuthoredField, BatchPolicy,
    Batchable, BranchPattern, BranchRead, BranchRuleDecl, ClassChild, ClassifiedInputs,
    ComponentDecl, ComponentJoin, Composes, DisclosedWith, EditVerb, EffectDecl, Emits, Emitted,
    EntityDecl, Expiring, ExtractFn, ExtractorDecl, FieldWriter, Formula, FormulaCause,
    FormulaRead, FormulaRefusal, FreshAuthentication, GovernanceWritten, GroupDecl, HeadReview,
    IdentifiableRelation, IndexDecl, IndexKind, InsertRow, JobRun, KeyDecl, KeyLife, Latest,
    LinkedInput, ManualCondition, MemoFootprint, NameField, NoKey, OncePer, OneOfDecl, Openness,
    OrderDecl, Owned, OwnerDecl, PageSpec, ParamDecl, ParamOp, Permanent, PlatformRecord,
    ProducerDecl, ProducerRef, ProjectionField, QueryAuthority, QueryDecl, QueryParam,
    QuestionSpec, QuorumApproval, RankOrder, ReachDecl, Read, RecordAccess, RecordDecl,
    RecordExpiry, RecordPlacement, RecordWriter, ReductionDecl, RelationDecl, Reproducibility,
    Reviewed, RowScope, RowSelection, SelectedField, SharedDecl, SplitsWith, TopologicalRank,
    Transition, UniqueDecl, WorthAbilities, WorthAction, WorthAspect, WorthBranch, WorthEffect,
    WorthEntity, WorthIndex, WorthNamingScheme, WorthOwned, WorthPrincipal, WorthProducer,
    WorthQuestion, WorthReach, WorthRecord, WorthRelation, WorthShared, WorthSubject,
    WritableField, WriteTarget, Writes, WritesField,
};
pub use crate::field::{
    decode_atomic, encode_atomic, AdmittedIn, BlobSlot, DeltaSum, ElementKeys, FieldShape,
    FieldType, MultikeyField, Ordinary, Profile, SecretSlot, SetMembers, StoredField, Structural,
    Summand,
};
pub use crate::fold::{FoldDecl, FoldRegistry, FoldSubject, ReaderFold, ReleasedFold, WorthFold};
pub use crate::group::{
    ComponentEnd, ComponentRef, GroupKey, GroupRef, MemberAddress, OwnerGroupKey, ReductionKey,
    WorthComponents, WorthGroup,
};
pub use crate::handles::{Approves, RelationId};
pub use crate::invariant::{
    BranchGateDecl, BranchPolicyDecl, ChangedKey, ChangedRow, CheckReads, Delta, EdgeDirection,
    Follow, FollowDecl, FollowHop, Follows, GateReads, InvariantScope, LinkChange, LinkDelta,
    LoweredGate, PolicyGate, Prior, Projected, ProjectedRow, ReferenceScope, Row,
    RowsAreReadInCheck, RuleBinding, RuleChanges, RuleCheck, RuleDecl, RuleInput, StoredRow, Watch,
    WorthBoundChangeRule, WorthBoundInvariant, WorthBranchPolicy, WorthGate, WorthInvariant,
    WorthReferenceGate, WorthRule, MAX_FOLLOW_HOPS,
};
pub use crate::kernel::ReferenceCheck;
pub use crate::key::{KeyPart, WorthKey};
pub use crate::names::name_digest;
pub use crate::naming::{NamingSchemeDecl, SplitRule, WorthNameDiscriminator, WorthNameRole};
pub use crate::observed::{ObservedChannelDecl, WorthObservedChannel};
pub use crate::parts::{FamilyAnswer, FamilyPart, Packed, PartKey, PartLayout};
pub use crate::pending::{
    EmittedEntity, EmittedNames, Endpoint, FollowField, KeyReach, New, OwnerKeyed, PendingRow,
    SubjectKeyed, Target, UnboundRelation,
};
pub use crate::probe::{
    lower_interval_probe, lower_ordered_probe, lower_partitioned_spatial_probe, lower_set_probe,
    lower_spatial_probe, IndexKey, NoProbe, OrderedProbe, RawIndexProbe, SetProbe,
};
pub use crate::program::{
    AbilitySet, Action, Behind, Binding, Branch, Contains, Declares, Departures, DetailOf,
    DetailPayload, DetailRefusalOf, Direction, Disputes, EarlierPresence, Effect, EndRef, Entity,
    EvaluatesField, FaceOf, Fold, HasResource, HostBound, Includes, Index, IndexListing, JoinEnd,
    ListedOrder, ManualBound, Naming, NoDetail, Observed, OpenOf, PairDecl, PairProducer, PathDecl,
    PathProducer, Policy, Probes, ProbesEarlier, Producer, ProgramEntry, ProgramParts,
    ProgramScope, ProjectResources, Query, QueryAccess, QueryAccessPlan, QueryBound, QuerySource,
    Ranked, Reach, Reaches, ReadsDeparting, ReadsEarlierField, ReadsField, ReadsFold,
    ReadsIncoming, ReadsLinked, ReadsNames, ReadsOutgoing, ReadsPredecessor, ReadsPresence,
    ReadsReduction, Record, Reduction, Relation, RowWriter, Rule, Scalar, Settled, SettledDecl,
    SettledKey, SettledProducer, SettledRef, Shares, SubjectAddress, SubjectRef, Targets, Uses,
    UsesEarlier, ValueRange, WitnessFields, WitnessedProducer, WorthCheck, WorthDeclaration,
    WorthPairProducer, WorthPart, WorthPathProducer, WorthReadSet, WorthSettledRow,
};
pub use crate::reduction::{ReductionRegistry, WorthReduction};
pub use crate::refusal::{NoRefusal, ProducerRefusal};
pub use crate::row::{
    disclosed_slot, Disclosed, FieldDecl, FieldId, FieldMarker, FieldRef, GroupField, OnBroken,
    RowSlots, Seal, Sealed, Shown, ViewSlots, WorthRow,
};
pub use crate::verdict::CheckVerdict;
pub use worth_authz::{
    AbilityId, BranchPolicyId, Bypass, Comparison, DisclosedField, FieldPolicy, GateId,
    PublicationEdits, RefOrigin, RelationKind, RowFilter, RowOrder, SortDirection,
};
pub use worth_id::{BranchMergePair, CommitSeq, Derivation, TableId};
pub use worth_value::{
    decode_admitted, decode_evolved, decode_key, encode_column, encode_key, summary_wire_bound,
    BlobRef, CanonicalF32, ColumnReader, ColumnWriter, DecodeBudget, DeleteRule,
    Error as ValueError, FoldDisclosure, FoldLaw, FoldMode, FoldTypes, Footprint, GraphLaw,
    KeyReader, KeyWriter, MergeLaw, OpaqueLayout, OrderedKey, PersistentNameId, RankedFootprint,
    RawBytes, References, SchemaDescriptor, SecretEnvelope, TypeFingerprint, Value, ValueKind,
    Whole,
};

/// The largest column value: a `WorthBinaryValue` whose minimum encoding exceeds it does not build.
pub const MAX_COLUMN_BYTES: usize = worth_value::RawBytes::MAXIMUM_LENGTH;
