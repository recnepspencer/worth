//! The declaration kinds a program is made of.

mod action;
mod entity;
mod index;
mod producer;
mod query;
mod record;
mod relation;

pub use action::{ActionDecl, WorthAction};
pub use entity::{EntityDecl, OneOfDecl, OwnerDecl, RowScope, UniqueDecl, WorthEntity, WorthOwned};
pub use index::{IndexDecl, IndexKind, WorthIndex};
pub use producer::{Evaluation, MemoFootprint, ProducerDecl, WorthProducer};
pub use query::{CompareOp, OrderDecl, ParamDecl, QueryDecl, WorthQuery};
pub use record::{RecordDecl, RecordPlacement, WorthAspect, WorthRecord};
pub use relation::{DeleteRule, GraphLaw, RelationDecl, WorthRelation};
