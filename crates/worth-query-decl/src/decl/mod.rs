//! The declaration kinds a program is made of.

mod ability;
mod action;
mod branch;
mod entity;
mod expression;
mod extract;
mod index;
mod producer;
mod projection;
mod query;
mod record;
mod relation;
mod scheme;

pub(crate) use ability::check_ability_sets;
pub use ability::{custom_slot, AbilitySetDecl, WorthAbilities};
pub use action::{ActionDecl, EffectPosture, WorthAction, Writes, WritesField};
pub(crate) use branch::{check_branch_rules, protection_for};
pub use branch::{BranchPattern, BranchRuleDecl, WorthBranch};
pub use entity::{
    AllOpen, EntityDecl, OneOfDecl, Openness, OwnerDecl, RowScope, UniqueDecl, WorthEntity,
    WorthOwned,
};
pub use expression::ManualCondition;
pub use extract::{ExtractFn, ExtractorDecl, RankOrder, WorthExtractor};
pub use index::{IndexDecl, IndexKind, WorthIndex};
pub use producer::{Evaluation, MemoFootprint, ProducerDecl, Reproducibility, WorthProducer};
pub use projection::WorthProjection;
pub(crate) use query::operand_type;
pub use query::{CompareOp, OrderDecl, ParamDecl, QueryAuthority, QueryDecl, WorthQuery};
pub use record::{RecordDecl, RecordPlacement, WorthAspect, WorthRecord};
pub use relation::{IdentifiableRelation, RelationDecl, WorthRelation};
pub use scheme::{LineagePosture, NamedKind, NamingSchemeDecl, SplitRule, WorthNamingScheme};
