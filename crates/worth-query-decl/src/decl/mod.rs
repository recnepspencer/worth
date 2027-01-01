//! The declaration kinds a program is made of.

mod ability;
mod action;
mod approval;
mod branch;
mod effect;
mod emission;
mod entity;
mod expression;
mod extract;
mod formula;
mod group;
mod index;
mod job;
pub use job::JobRun;
mod linked;
mod read;
pub use read::{ProducerRef, Read};
mod producer;
mod reduction;
pub use reduction::ReductionDecl;
pub(crate) use reduction::ReductionLaw;
mod projection;
mod query;
mod record;
mod relation;
mod scheme;
mod written;

pub(crate) use ability::check_ability_sets;
pub use ability::{AbilitySetDecl, WorthAbilities};
pub use action::{
    __EmptyAction, ActionDecl, ActionWrite, AuthoredField, BatchPolicy, Batchable, Composes,
    EditVerb, FieldWriter, FreshAuthentication, HeadReview, Latest, OncePer, QuorumApproval,
    Reviewed, Transition, WorthAction, WorthApprovalCase, WorthEmptyAction, WritableField,
    WriteTarget, Writes, WritesField,
};
pub use approval::{ApprovalRule, ApprovalTrigger};
pub(crate) use branch::{check_branch_rules, protection_for};
pub use branch::{BranchPattern, BranchRuleDecl, WorthBranch};
pub use effect::{EffectDecl, WorthEffect};
pub use emission::{__Emission, Authored, Emitted, KeyDecl, KeyLife};
pub use entity::{
    AllOpen, DisclosedWith, EntityDecl, InsertRow, NoKey, OneOfDecl, Openness, OwnerDecl, RowScope,
    UniqueDecl, WorthEntity, WorthOwned, WorthPrincipal,
};
pub use expression::ManualCondition;
pub use extract::{ExtractFn, ExtractorDecl, RankOrder, WorthExtractor};
pub use formula::{Formula, FormulaCause, FormulaRead, FormulaRefusal};
pub use group::{ComponentDecl, ComponentJoin, GroupDecl, WorthSubject};
pub use index::{ClassChild, IndexDecl, IndexKind, WorthIndex};
pub use linked::LinkedInput;
pub use producer::{
    Answer, ClassifiedInputs, Emits, MemoFootprint, ProducerDecl, QuestionSpec, Reproducibility,
    SharedDecl, WorthProducer, WorthQuestion, WorthShared,
};
pub use projection::{ProjectionField, RowSelection, SelectedField};
pub use query::{OrderDecl, PageSpec, ParamDecl, ParamOp, QueryAuthority, QueryDecl, QueryParam};
pub use record::{
    ActionWritten, AdmitsReader, BranchRead, Expiring, GovernanceWritten, Owned, Permanent,
    PlatformRecord, RecordAccess, RecordDecl, RecordExpiry, RecordPlacement, RecordWriter,
    WorthAspect, WorthRecord,
};
pub use relation::{
    IdentifiableRelation, ReachDecl, RelationDecl, TopologicalRank, WorthReach, WorthRelation,
};
pub(crate) use scheme::sealed::Name;
pub use scheme::{NameField, NamedRef, SplitsWith, WorthNamingScheme};
pub use written::{admit_written, reads_itself};
