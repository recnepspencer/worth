//! Co-disclosure classes lowered: each entity declared `disclosed_with` an
//! owner gets one relation from its rows to their owner, kept by the spine
//! (at most one owner, in the owner's partition, deleted with it), its
//! rows inherit every right on their owner through it, and the spine's
//! class registry names it. Rows of a class are placed by the spine's
//! class door: an owner alone in a cluster of its own, a child in its
//! owner's.

use std::collections::BTreeMap;

use worth_authz::{RebacPolicy, RelationKind};
use worth_id::TableId;
use worth_query_decl::EntityDecl;
use worth_relational::{RelationDecl, SchemaBuilder};
use worth_value::{DeleteRule, GraphLaw};

use super::EntityLayout;
use worth_id::name_id;

/// Where an entity's rows stand in a co-disclosure class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClassSide {
    /// Some entity is disclosed with this one's rows.
    Owner,
    /// Each row is disclosed with the row of table `owner` its field
    /// `via` names.
    Child { via: usize, owner: TableId },
}

/// The relation a child entity's rows point at their owner through.
fn via_kind(child: &EntityDecl) -> u32 {
    name_id("disclosed", child.name())
}

/// `policy`, inheriting every right on an owner row through each class's
/// relation, so a child row is seen exactly as its owner is.
pub(super) fn inheriting(entities: &[EntityDecl], policy: RebacPolicy) -> RebacPolicy {
    (entities.iter())
        .filter(|entity| entity.disclosure_owner().is_some())
        .fold(policy, |policy, child| {
            policy.inherit_through(RelationKind::new(via_kind(child)))
        })
}

/// Declares every class on `builder` and records each side in its layout.
pub(super) fn lower_classes(
    entities: &[EntityDecl],
    layouts: &mut BTreeMap<TableId, EntityLayout>,
    mut builder: SchemaBuilder,
) -> SchemaBuilder {
    let laws = [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
        GraphLaw::OnDelete(DeleteRule::Cascade),
    ];
    for child in entities {
        let Some(class) = child.disclosure_owner() else {
            continue;
        };
        let kind = via_kind(child);
        let relation = RelationDecl::new(kind, child.table(), class.table()).laws(&laws);
        builder = (builder.relation(relation)).disclosed_with(child.table(), class.table(), kind);
        if let Some(layout) = layouts.get_mut(&child.table()) {
            layout.class = Some(ClassSide::Child {
                via: class.via(),
                owner: class.table(),
            });
        }
        if let Some(layout) = layouts.get_mut(&class.table()) {
            layout.class = Some(ClassSide::Owner);
        }
    }
    builder
}
