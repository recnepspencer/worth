//! Declared indexes lowered to relational indexes. Ordered and interval
//! indexes key the row aspect's declared fields; BM25, postings, `each`
//! and spatial indexes read a derived aspect the host keeps beside the
//! row: through the declared extractor, the collection's own element keys,
//! or a box's integer grid corners.

use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{ElementKeys, ExtractorDecl, IndexDecl as Declared, IndexKind, RankOrder};
use worth_relational::{AspectDecl, Extractor, IndexDecl, SchemaBuilder};
use worth_value::Value;

use super::entity::{Derived, DerivedAspect, EntityLayout};
use super::ids::{aspect_id, stricter};
use crate::Error;

/// How the host answers through one declared index.
#[derive(Clone, Copy, Debug)]
pub(crate) enum IndexPlan {
    /// Probes the row aspect's ordered index on the first key field.
    Ordered {
        fields: &'static [u16],
    },
    Interval,
    /// BM25 over the derived text aspect, in relevance order.
    Text {
        aspect: SchemaAspectId,
        rank: RankOrder,
    },
    /// Exact, all-of, any-of and range probes of extracted keys.
    Postings {
        aspect: SchemaAspectId,
    },
    /// Grid candidates of the derived corner aspect, narrowed by the exact
    /// box test on `field`.
    Spatial {
        aspect: SchemaAspectId,
        field: usize,
        axes: u8,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LoweredIndex {
    /// The table of the indexed entity's rows.
    pub(crate) table: TableId,
    pub(crate) plan: IndexPlan,
}

pub(super) fn lower_indexes(
    declared: &[Declared],
    layouts: &mut BTreeMap<TableId, EntityLayout>,
    mut builder: SchemaBuilder,
) -> Result<(SchemaBuilder, BTreeMap<&'static str, LoweredIndex>), Error> {
    let mut plans = BTreeMap::new();
    for (position, index) in declared.iter().enumerate() {
        let layout = layouts
            .get_mut(&TableId::derive(index.on()))
            .ok_or(Error::unsupported(
                index.name(),
                "indexes over records are not lowered yet; index an entity",
            ))?;
        let (row, table) = (layout.row, layout.table);
        let plan = match index.kind() {
            IndexKind::Ordered { fields } => {
                let Some(&first) = fields.first() else {
                    return Err(Error::unsupported(
                        index.name(),
                        "an ordered index orders by at least one field",
                    ));
                };
                builder = builder.index(IndexDecl::Ordered {
                    aspect: row,
                    field: usize::from(first),
                });
                IndexPlan::Ordered { fields }
            }
            IndexKind::Interval { start, end } => {
                let (low, high) = (usize::from(start), usize::from(end));
                builder = builder.index(IndexDecl::Interval {
                    aspect: row,
                    low,
                    high,
                });
                IndexPlan::Interval
            }
            IndexKind::Bm25 {
                fields,
                extractor,
                rank,
            } => {
                let fields: Vec<usize> = fields.iter().map(|f| usize::from(*f)).collect();
                let aspect = aspect_id(layout.name, "text", position);
                let source = match (extractor, &fields[..]) {
                    (None, _) => Derived::Joined(fields.clone()),
                    (Some(_), [field]) => Derived::Field(*field),
                    (Some(_), _) => {
                        return Err(Error::unsupported(
                            index.name(),
                            "an extractor reads exactly one field",
                        ))
                    }
                };
                builder = builder
                    .aspect(AspectDecl::fields(
                        aspect,
                        table,
                        &[derived_policy(index, layout, &fields)?],
                    ))
                    .index(IndexDecl::Text { aspect, field: 0 });
                if let Some(extractor) = extractor {
                    builder = builder.extract(aspect, extracting(extractor));
                }
                layout.derived.push(DerivedAspect { aspect, source });
                IndexPlan::Text { aspect, rank }
            }
            IndexKind::Postings { field, extractor } => {
                let field = usize::from(field);
                let aspect = aspect_id(layout.name, "postings", position);
                builder = builder
                    .aspect(AspectDecl::fields(
                        aspect,
                        table,
                        &[derived_policy(index, layout, &[field])?],
                    ))
                    .index(IndexDecl::Multikey { aspect })
                    .extract(aspect, extracting(extractor));
                layout.derived.push(DerivedAspect {
                    aspect,
                    source: Derived::Field(field),
                });
                IndexPlan::Postings { aspect }
            }
            IndexKind::Spatial { field, .. } => {
                let field = usize::from(field);
                let axes = (layout.fields.get(field))
                    .and_then(|decl| decl.shape().spatial_dimensions())
                    .ok_or(Error::unsupported(
                        index.name(),
                        "a spatial index keys a SpatialBox",
                    ))?;
                let aspect = aspect_id(layout.name, "spatial", position);
                let policy = derived_policy(index, layout, &[field])?;
                builder = builder
                    .aspect(AspectDecl::fields(aspect, table, &[policy; 6]))
                    .index(IndexDecl::Spatial { aspect });
                let source = Derived::Corners { field, axes };
                layout.derived.push(DerivedAspect { aspect, source });
                IndexPlan::Spatial {
                    aspect,
                    field,
                    axes,
                }
            }
            IndexKind::Each { field, keys } => {
                let field = usize::from(field);
                let aspect = aspect_id(layout.name, "each", position);
                let policy = derived_policy(index, layout, &[field])?;
                builder = builder
                    .aspect(AspectDecl::fields(aspect, table, &[policy]))
                    .index(IndexDecl::Multikey { aspect })
                    .extract(aspect, elements(keys));
                let source = Derived::Field(field);
                layout.derived.push(DerivedAspect { aspect, source });
                IndexPlan::Postings { aspect }
            }
        };
        plans.insert(
            index.name(),
            LoweredIndex {
                table: layout.table,
                plan,
            },
        );
    }
    Ok((builder, plans))
}

/// A derived aspect discloses no more than its strictest source field; a
/// secret never feeds an index.
fn derived_policy(
    index: &Declared,
    layout: &EntityLayout,
    fields: &[usize],
) -> Result<FieldPolicy, Error> {
    let policy = fields
        .iter()
        .filter_map(|field| layout.fields.get(*field))
        .fold(FieldPolicy::Open, |policy, field| {
            stricter(policy, field.shape().policy())
        });
    match policy {
        FieldPolicy::Secret => Err(Error::unsupported(
            index.name(),
            "a secret field never feeds an index",
        )),
        policy @ (FieldPolicy::Open | FieldPolicy::Sensitive) => Ok(policy),
    }
}

/// The relational extractor posting each element of a stored collection.
fn elements(keys: ElementKeys) -> Extractor {
    Extractor::new(move |input| match input.fields().first() {
        Some(value) => keys
            .keys(value)
            .map_err(|refused| worth_relational::Error::Producer(refused.to_string())),
        None => Ok(Vec::new()),
    })
}

/// The relational extractor running a declared one over the stored text,
/// bytes or blob of the derived aspect.
fn extracting(extractor: ExtractorDecl) -> Extractor {
    Extractor::new(move |input| {
        let content = match input.fields().first() {
            Some(Value::Text(text)) => text.as_bytes().to_vec(),
            Some(Value::Bytes(bytes)) => bytes.as_bytes().to_vec(),
            Some(Value::Blob(blob)) => input.blob(blob)?,
            _ => return Ok(Vec::new()),
        };
        extractor
            .extract(&content)
            .map_err(|refused| worth_relational::Error::Producer(refused.to_string()))
    })
}
