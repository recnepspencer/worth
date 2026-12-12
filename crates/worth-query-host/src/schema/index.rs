//! Declared indexes lowered to relational indexes. An index over one field
//! keys that field's own aspect directly (ordered, single-field BM25,
//! postings and `each`), so an edit of another field never touches it;
//! only a composite index reads a synthetic aspect beside the fields
//! ([`Projection`]): several texts joined, an interval's two bounds, or a
//! box's integer grid corners, each settled by the spine from the fields
//! a commit, merge, pick or revert leaves. One field feeds at most one
//! extractor.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{ElementKeys, ExtractorDecl, IndexDecl as Declared, IndexKind, RankOrder};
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
    GroupSum {
        owner: TableId,
        aspect: SchemaAspectId,
        logical: usize,
        slot: usize,
    },
    /// Probes the first key field's ordered index.
    Ordered { leading: Option<usize> },
    /// Stabs the derived interval aspect.
    Interval { aspect: SchemaAspectId },
    /// BM25 over a text field's aspect (or the joined texts), in
    /// relevance order.
    Text {
        aspect: SchemaAspectId,
        rank: RankOrder,
    },
    /// Exact, all-of, any-of and range probes of extracted keys.
    Postings { aspect: SchemaAspectId },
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
    layouts: &BTreeMap<TableId, EntityLayout>,
    mut builder: SchemaBuilder,
) -> Result<(SchemaBuilder, BTreeMap<&'static str, LoweredIndex>), Error> {
    let mut plans = BTreeMap::new();
    let mut extracted = BTreeSet::new();
    let mut ordered = BTreeSet::new();
    for (position, index) in declared.iter().enumerate() {
        let layout = layouts
            .get(&TableId::derive(index.on()))
            .ok_or(Error::unsupported(
                index.name(),
                "indexes over records are not lowered yet; index an entity",
            ))?;
        let table = layout.table;
        let mut extract =
            |aspect: SchemaAspectId, extractor: Extractor, builder: SchemaBuilder| match extracted
                .insert(aspect)
            {
                true => Ok(builder.extract(aspect, extractor)),
                false => Err(Error::unsupported(
                    index.name(),
                    "a field feeds one extracting index",
                )),
            };
        let plan = match index.kind() {
            IndexKind::GroupSum {
                owner,
                bucket,
                amount,
                unit,
            } => {
                let Some(super::ClassSide::Child { via, owner: class }) = layout.class else {
                    return Err(Error::unsupported(
                        index.name(),
                        "a group requires a co-disclosed child",
                    ));
                };
                let mut sources = [SchemaAspectId::new(0); 3];
                for (target, field) in sources.iter_mut().zip([owner, bucket, amount]) {
                    let at = usize::from(field);
                    let slot = layout.slot(at)?;
                    let valid = layout.fields.get(at).is_some_and(|f| {
                        f.shape().policy() == FieldPolicy::Open
                            && !f.shape().is_optional()
                            && !f.shape().is_multikey()
                            && f.derivation().is_none()
                            && f.formula().is_none()
                            && if field == owner {
                                via == at && f.shape().target().map(TableId::derive) == Some(class)
                            } else {
                                f.identity() == <i64 as worth_query_decl::FieldType>::IDENTITY
                            }
                    });
                    if slot.members.is_some() || !valid {
                        return Err(Error::unsupported(index.name(), "invalid group source"));
                    }
                    *target = slot.aspect;
                }
                let aspect = aspect_id(index.name(), "group_sum", position);
                builder = builder.index(IndexDecl::GroupSum {
                    aspect,
                    sources,
                    unit,
                });
                IndexPlan::GroupSum {
                    owner: class,
                    aspect,
                    logical: position,
                    slot: 0,
                }
            }
            IndexKind::Ordered { fields } => {
                let Some(&first) = fields.first() else {
                    return Err(Error::unsupported(
                        index.name(),
                        "an ordered index orders by at least one field",
                    ));
                };
                // Named plans can share the same physical leading-key tree.
                let aspect = layout.aspect_of(usize::from(first))?;
                if ordered.insert(aspect) {
                    builder = builder.index(IndexDecl::Ordered { aspect, field: 0 });
                }
                IndexPlan::Ordered {
                    leading: index.open_leading_key(layout.fields),
                }
            }
            IndexKind::Interval { start, end } => {
                let (start, end) = (usize::from(start), usize::from(end));
                let aspect = aspect_id(layout.name, "interval", position);
                let policy = derived_policy(index, layout, &[start, end])?;
                let bounds = Projection::Interval([layout.slot(start)?, layout.slot(end)?]);
                builder = bounds
                    .install_index(builder, AspectDecl::fields(aspect, table, &[policy; 2]))
                    .index(IndexDecl::Interval {
                        aspect,
                        low: 0,
                        high: 1,
                    });
                IndexPlan::Interval { aspect }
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
                        builder =
                            joined.install_index(builder, AspectDecl::field(aspect, table, policy));
                        aspect
                    }
                    (Some(_), _) => {
                        return Err(Error::unsupported(
                            index.name(),
                            "an extractor reads exactly one field",
                        ))
                    }
                };
                builder = builder.index(IndexDecl::Text { aspect, field: 0 });
                if let Some(extractor) = extractor {
                    builder = extract(aspect, extracting(extractor), builder)?;
                }
                IndexPlan::Text { aspect, rank }
            }
            IndexKind::Postings { field, extractor } => {
                let field = usize::from(field);
                derived_policy(index, layout, &[field])?;
                let aspect = layout.aspect_of(field)?;
                builder = builder.index(IndexDecl::Multikey { aspect });
                builder = extract(aspect, extracting(extractor), builder)?;
                IndexPlan::Postings { aspect }
            }
            IndexKind::Spatial { field } => {
                let field = usize::from(field);
                let axes = (layout.fields.get(field))
                    .and_then(|decl| decl.shape().spatial_dimensions())
                    .ok_or(Error::unsupported(
                        index.name(),
                        "a spatial index keys a SpatialBox",
                    ))?;
                let aspect = aspect_id(layout.name, "spatial", position);
                let policy = derived_policy(index, layout, &[field])?;
                let corners = Projection::Corners {
                    field: layout.slot(field)?,
                    axes,
                };
                builder = corners
                    .install_index(builder, AspectDecl::fields(aspect, table, &[policy; 6]))
                    .index(IndexDecl::Spatial { aspect });
                IndexPlan::Spatial {
                    aspect,
                    field,
                    axes,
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
                    None => elements(keys),
                };
                builder = builder.index(IndexDecl::Multikey { aspect });
                builder = extract(aspect, posted, builder)?;
                IndexPlan::Postings { aspect }
            }
        };
        if let Some(owner) = layout.owner
            && let IndexPlan::Postings { aspect }
            | IndexPlan::Interval { aspect }
            | IndexPlan::Spatial { aspect, .. } = plan
        {
            builder = builder.partition_index(aspect, owner.aspect);
        }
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
    let policies = (fields.iter())
        .filter_map(|field| layout.fields.get(*field))
        .map(|field| field.shape().policy());
    FieldPolicy::fed(policies).ok_or_else(|| {
        Error::unsupported(
            index.name(),
            "a secret field, or fields gated differently, never feed an index",
        )
    })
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
