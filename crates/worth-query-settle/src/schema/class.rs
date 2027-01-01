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
use worth_query_decl::lowering::EntityDecl;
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
    }
    builder
}

/// A label and ordinary text share the same physical cell. Reopening must
/// still distinguish their bounds, inherited profiles and reader authority.
/// Frame in declaration-name order so module registration order is immaterial.
pub(super) fn profile_binding(
    parts: &worth_query_decl::lowering::ProgramParts,
) -> Result<Option<[u8; 32]>, crate::Error> {
    use worth_id::{usize_to_u64, Derivation, Domain};

    let entities = parts
        .entities
        .iter()
        .chain(parts.settled.iter().map(|r| r.layout()))
        .map(|e| (e.name(), (e.is_structural(), e.field_decls())));
    let records = parts
        .records
        .iter()
        .map(|r| (r.name(), (false, r.field_decls())));
    let mut rows: BTreeMap<_, _> = entities.chain(records).collect();
    for relation in parts.relations {
        let fields = relation.field_decls();
        if !fields.is_empty() {
            let structural = rows
                .get(relation.from())
                .is_some_and(|(profile, _)| *profile);
            rows.insert(relation.name(), (structural, fields));
        }
    }
    rows.retain(|_, (structural, fields)| {
        *structural
            || fields.iter().any(|f| {
                f.contains_label() || !f.written_by_actions().is_empty() || f.has_initial()
            })
    });
    let shared: BTreeMap<_, _> = parts
        .producers
        .iter()
        .flat_map(|p| {
            p.shared()
                .iter()
                .map(move |q| ((p.name(), q.input.namespace()), q))
        })
        .collect();
    if rows.is_empty() && parts.folds.is_empty() && shared.is_empty() {
        return Ok(None);
    }
    let mut hash = Derivation::new(Domain::Declarations).u64(usize_to_u64(rows.len()));
    for (row, (structural, fields)) in rows {
        hash = hash
            .framed(row.as_bytes())
            .fixed(&[u8::from(structural)])
            .u64(usize_to_u64(fields.len()));
        for field in fields {
            hash = hash
                .framed(field.name().as_bytes())
                .u64(field.identity().identity_tag())
                .fixed(&[u8::from(field.contains_label())]);
            let writers = field.written_by_actions();
            if !writers.is_empty() || field.has_initial() {
                hash = hash
                    .fixed(b"field-authority-v1")
                    .u64(usize_to_u64(writers.len()));
                let mut sorted: Vec<&str> = writers.to_vec();
                sorted.sort_unstable();
                for writer in sorted {
                    hash = hash.framed(writer.as_bytes());
                }
                if field.initializes_actor() {
                    hash = hash.fixed(&[2]);
                    continue;
                }
                match field.initial_value()? {
                    Some(val) => {
                        let encoded = worth_value::encode_column(&[val])?;
                        hash = hash.fixed(&[1]).framed(encoded.as_bytes());
                    }
                    None => {
                        hash = hash.fixed(&[0]);
                    }
                }
            }
        }
    }
    let readers: BTreeMap<_, _> = parts
        .producers
        .iter()
        .map(|p| (p.name(), p.label_fields()))
        .chain(parts.pair_producers.iter().map(|p| (p.name(), p.labels)))
        .chain(parts.path_producers.iter().map(|p| (p.name(), p.labels)))
        .filter(|(_, fields)| !fields.is_empty())
        .collect();
    for (reader, fields) in readers {
        hash = hash
            .framed(reader.as_bytes())
            .u64(usize_to_u64(fields.len()));
        let mut ids = fields.to_vec();
        ids.sort_unstable_by_key(|id| (id.row(), id.index()));
        for field in ids {
            hash = hash
                .framed(field.row().as_bytes())
                .u64(usize_to_u64(field.index()));
        }
    }
    for ((reader, name), q) in shared {
        hash = hash
            .fixed(b"shared-evaluation-v3")
            .framed(reader.as_bytes())
            .framed(name.as_bytes())
            .u64(u64::from(q.version))
            .u64(q.input.identity_tag())
            .u64(q.output.identity_tag());
    }
    let folds: BTreeMap<_, _> = parts.folds.iter().map(|f| (f.name(), f)).collect();
    for (name, fold) in folds {
        use worth_query_decl::lowering::FoldMode;
        let (mode, reason) = match fold.mode() {
            FoldMode::Default => (0, ""),
            FoldMode::WithheldTargets { reason } => (1, reason),
            FoldMode::Releases { reason } => (2, reason),
        };
        let output = fold.producer().output();
        hash = hash
            .fixed(b"relation-fold-v1")
            .framed(name.as_bytes())
            .u64(u64::from(fold.producer().version()))
            .framed(fold.along().name().as_bytes())
            .u64(mode)
            .framed(reason.as_bytes())
            .framed(output.namespace().as_bytes())
            .u64(u64::from(output.version()))
            .u64(output.schema_digest());
        for positions in [fold.node(), fold.edge()] {
            hash = hash.u64(usize_to_u64(positions.len()));
            for &i in positions {
                hash = hash.u64(usize_to_u64(i));
            }
        }
    }
    Ok(Some(hash.finish()))
}
