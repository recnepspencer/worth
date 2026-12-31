//! Ordered queries share a leading-field tree. Neighbor probes use the
//! full ordered key. Project composite keys and give owned ordered keys
//! their own partition when the same field also feeds postings.
//! The same projection runs in the edit prefix and during settlement.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::FieldPolicy;
use worth_id::{usize_to_u64, Derivation, Domain, SchemaAspectId, TableId};
use worth_query_decl::lowering::FieldShape;
use worth_query_decl::{
    lowering::ElementKeys, lowering::ExtractorDecl, lowering::IndexDecl as Declared,
    lowering::IndexKind, lowering::RankOrder,
};
use worth_relational::{AspectDecl, Extractor, IndexDecl, SchemaBuilder};
use worth_value::Value;

use super::entity::EntityLayout;
use super::ids::aspect_id;
use super::projection::Projection;
use crate::Error;

/// How the host answers through one declared index.
#[derive(Clone, Copy, Debug)]
pub(crate) enum IndexPlan {
    /// Logical declaration and final physical position remain distinct.
    Reduction {
        owner: TableId,
        aspect: SchemaAspectId,
        logical: usize,
        slot: usize,
    },
    /// The optional open leading path and the full key used for neighbor reads.
    Ordered {
        leading: Option<usize>,
        aspect: SchemaAspectId,
        fields: &'static [u16],
        row: &'static [worth_query_decl::lowering::FieldDecl],
    },
    /// Stabs the derived interval aspect.
    Interval {
        aspect: SchemaAspectId,
        key: FieldShape,
    },
    /// BM25 over a text field's aspect (or the joined texts), in
    /// relevance order.
    Text {
        aspect: SchemaAspectId,
        rank: RankOrder,
    },
    /// Exact, all-of, any-of and range probes of extracted keys.
    Postings {
        aspect: SchemaAspectId,
        key: FieldShape,
    },
    /// Grid candidates of the derived corner aspect, narrowed by the exact
    /// box test on `field`.
    Spatial {
        aspect: SchemaAspectId,
        field: usize,
        partition: Option<(usize, FieldShape)>,
        axes: u8,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LoweredIndex {
    /// The table of the indexed entity's rows.
    pub(crate) table: TableId,
    pub(crate) plan: IndexPlan,
    pub(crate) derived_input: bool,
}

pub(super) fn lower_indexes(
    declared: &[Declared],
    layouts: &BTreeMap<TableId, EntityLayout>,
    mut builder: SchemaBuilder,
) -> Result<(SchemaBuilder, BTreeMap<&'static str, LoweredIndex>), Error> {
    let mut definitions = Derivation::new(Domain::Declarations).u64(usize_to_u64(declared.len()));
    let mut plans = BTreeMap::new();
    let mut extracted = BTreeSet::new();
    let mut ordered = BTreeSet::new();
    let postings: BTreeSet<_> = declared
        .iter()
        .filter_map(|d| {
            if let IndexKind::Postings { field, .. } = d.kind() {
                Some((d.on(), field))
            } else {
                None
            }
        })
        .collect();
    for (position, index) in declared.iter().enumerate() {
        let unsupported = |reason| Error::unsupported(index.name(), reason);
        let layout = layouts
            .get(&TableId::derive(index.on()))
            .ok_or(unsupported("an index requires a branch entity layout"))?;
        definitions = bind_definition(definitions, index, layout)?;
        let table = layout.table;
        let mut extract =
            |aspect: SchemaAspectId, extractor: Extractor, builder: SchemaBuilder| match extracted
                .insert(aspect)
            {
                true => Ok(builder.extract(aspect, extractor)),
                false => Err(unsupported("a field feeds one extracting index")),
            };
        let plan = match index.kind() {
            IndexKind::Ordered { fields } => {
                let Some(&first) = fields.first() else {
                    return Err(unsupported("an ordered index orders by at least one field"));
                };
                // Named plans can share the same physical leading-key tree.
                let aspect = layout.aspect_of(usize::from(first))?;
                if ordered.insert(aspect) {
                    builder = builder.index(IndexDecl::Ordered { aspect, field: 0 });
                }
                // The query planner still uses the shared leading path.
                // A neighbor seek must order by every component.
                let shares_postings = (layout.owner.is_some() || layout.class.is_some())
                    && postings.contains(&(index.on(), first));
                let aspect = if fields.len() == 1 && !shares_postings {
                    aspect
                } else {
                    let aspect = aspect_id(layout.name, "ordered", position);
                    let keys: Vec<_> = fields.iter().map(|&f| usize::from(f)).collect();
                    let policy = derived_policy(index, layout, &keys)?;
                    builder = Projection::Ordered(layout.slots_of(&keys)?)
                        .install_index(
                            index.name(),
                            builder,
                            AspectDecl::field(aspect, table, policy),
                        )
                        .index(IndexDecl::Ordered { aspect, field: 0 });
                    aspect
                };
                IndexPlan::Ordered {
                    aspect,
                    fields,
                    row: layout.fields,
                    leading: index.open_leading_key(layout.fields),
                }
            }
            IndexKind::Interval { start, end } => {
                let (start, end) = (usize::from(start), usize::from(end));
                let aspect = aspect_id(layout.name, "interval", position);
                let policy = derived_policy(index, layout, &[start, end])?;
                let bounds = Projection::Interval([layout.slot(start)?, layout.slot(end)?]);
                builder = bounds
                    .install_index(
                        index.name(),
                        builder,
                        AspectDecl::fields(aspect, table, &[policy; 2]),
                    )
                    .index(IndexDecl::Interval {
                        aspect,
                        low: 0,
                        high: 1,
                    });
                let key = layout
                    .fields
                    .get(start)
                    .ok_or(Error::Undeclared { name: index.name() })?
                    .shape();
                if !layout
                    .fields
                    .get(end)
                    .is_some_and(|field| field.shape().same_key_type(key))
                {
                    return Err(unsupported(
                        "interval start and end fields must have the same type",
                    ));
                }
                IndexPlan::Interval { aspect, key }
            }
            IndexKind::Bm25 {
                fields,
                extractor,
                rank,
            } => {
                let fields: Vec<usize> = fields.iter().map(|f| usize::from(*f)).collect();
                let policy = derived_policy(index, layout, &fields)?;
                let aspect = match (extractor, &fields[..]) {
                    (_, [field]) => layout.aspect_of(*field)?,
                    (None, _) => {
                        let aspect = aspect_id(layout.name, "text", position);
                        let joined = Projection::Joined(layout.slots_of(&fields)?);
                        builder = joined.install_index(
                            index.name(),
                            builder,
                            AspectDecl::field(aspect, table, policy),
                        );
                        aspect
                    }
                    (Some(_), _) => {
                        return Err(unsupported("an extractor reads exactly one field"))
                    }
                };
                builder = builder.index(IndexDecl::Text { aspect, field: 0 });
                if let Some(extractor) = extractor {
                    builder = extract(aspect, extracting(index.name(), extractor), builder)?;
                }
                IndexPlan::Text { aspect, rank }
            }
            IndexKind::Postings { field, extractor } => {
                let field = usize::from(field);
                derived_policy(index, layout, &[field])?;
                let aspect = layout.aspect_of(field)?;
                builder = builder.index(IndexDecl::Multikey { aspect });
                builder = extract(aspect, extracting(index.name(), extractor), builder)?;
                IndexPlan::Postings {
                    aspect,
                    key: extractor.key(),
                }
            }
            IndexKind::Spatial { field, partition } => {
                let field = usize::from(field);
                let axes = (layout.fields.get(field))
                    .and_then(|decl| decl.shape().spatial_dimensions())
                    .ok_or(unsupported("a spatial index keys a SpatialBox"))?;
                let aspect = aspect_id(layout.name, "spatial", position);
                let partition = partition.map(usize::from);
                let sources: Vec<_> = std::iter::once(field).chain(partition).collect();
                let policy = derived_policy(index, layout, &sources)?;
                let fields = layout.slots_of(&sources)?;
                let width = 6 + usize::from(partition.is_some());
                builder = Projection::Corners { fields, axes }
                    .install_index(
                        index.name(),
                        builder,
                        AspectDecl::fields(aspect, table, &vec![policy; width]),
                    )
                    .index(IndexDecl::Spatial { aspect });
                let partition =
                    partition.and_then(|at| layout.fields.get(at).map(|f| (at, f.shape())));
                IndexPlan::Spatial {
                    aspect,
                    field,
                    axes,
                    partition,
                }
            }
            IndexKind::Each { field, keys } => {
                let field = usize::from(field);
                derived_policy(index, layout, &[field])?;
                let aspect = layout.aspect_of(field)?;
                // An additive set's cell already holds one value per member.
                let members = layout.slots.get(field).and_then(|slot| slot.members);
                let posted = match members {
                    Some(_) => Extractor::new(|input| Ok(input.fields().to_vec())),
                    None => elements(index.name(), keys),
                };
                builder = builder.index(IndexDecl::Multikey { aspect });
                builder = extract(aspect, posted.with_binding(keys.binding()), builder)?;
                IndexPlan::Postings {
                    aspect,
                    key: keys.shape(),
                }
            }
        };
        let partition = match layout.class {
            Some(super::ClassSide::Child { via, .. }) => Some(layout.aspect_of(via)?),
            _ => layout.owner.map(|o| o.aspect),
        };
        if let Some(owner) = partition
            && let IndexPlan::Ordered { aspect, .. }
            | IndexPlan::Postings { aspect, .. }
            | IndexPlan::Interval { aspect, .. }
            | IndexPlan::Spatial { aspect, .. } = plan
        {
            builder = builder.partition_index(aspect, owner);
        }
        let derived = |f: u16| {
            layout
                .fields
                .get(usize::from(f))
                .is_some_and(worth_query_decl::lowering::FieldDecl::is_computed)
        };
        let derived_input = match index.kind() {
            IndexKind::Ordered { fields } => fields.iter().copied().any(derived),
            IndexKind::Interval { start, end } => derived(start) || derived(end),
            IndexKind::Spatial { field, partition } => {
                derived(field) || partition.is_some_and(derived)
            }
            IndexKind::Bm25 { .. } | IndexKind::Each { .. } | IndexKind::Postings { .. } => false,
        };
        plans.insert(
            index.name(),
            LoweredIndex {
                table: layout.table,
                plan,
                derived_input,
            },
        );
    }
    if !declared.is_empty() {
        builder = builder.named_index_binding(definitions.finish());
    }
    Ok((builder, plans))
}

impl IndexPlan {
    /// Membership needs the box followed by the optional partition key.
    pub(crate) fn membership_columns(self) -> Option<Vec<usize>> {
        let Self::Spatial {
            field, partition, ..
        } = self
        else {
            return None;
        };
        let mut fields = vec![field];
        fields.extend(partition.map(|p| p.0));
        Some(fields)
    }
}

mod definition;
use definition::{bind_definition, derived_policy, elements, extracting};
