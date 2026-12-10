//! The declaration kinds a program is made of.

mod ability;
mod action;
mod branch;
mod entity;
mod extract;
mod index;
mod producer;
mod query;
mod record;
mod relation;
mod scheme;

pub(crate) use ability::check_ability_sets;
pub use ability::{custom_slot, AbilitySetDecl, WorthAbilities};
pub use action::{ActionDecl, EffectPosture, WorthAction};
pub(crate) use branch::{check_branch_rules, protection_for};
pub use branch::{BranchPattern, BranchRuleDecl, WorthBranch};
pub use entity::{EntityDecl, OneOfDecl, OwnerDecl, RowScope, UniqueDecl, WorthEntity, WorthOwned};
pub use extract::{ExtractFn, ExtractorDecl, RankOrder, WorthExtractor};
pub use index::{IndexDecl, IndexKind, WorthIndex};
pub use producer::{
    Evaluation, MemoFootprint, ProducerDecl, Reproducibility, SignalRef, WorthProducer,
};
pub use query::{CompareOp, OrderDecl, ParamDecl, QueryAuthority, QueryDecl, WorthQuery};
pub use record::{RecordDecl, RecordPlacement, WorthAspect, WorthRecord};
pub use relation::{DeleteRule, GraphLaw, RelationDecl, WorthRelation};
pub use scheme::{
    ContinuityRule, LineagePosture, NamedKind, NamingSchemeDecl, SplitRule, WorthNamingScheme,
};
