//! Ordered queries share a leading-field tree. Neighbor probes use the
//! full ordered key. Project composite keys and give owned ordered keys
//! their own partition when the same field also feeds postings.
//! The same projection runs in the edit prefix and during settlement.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::FieldPolicy;
use worth_id::{usize_to_u64, Derivation, Domain, SchemaAspectId, TableId};
use worth_query_decl::FieldShape;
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
    /// The optional open leading path and the full key used for neighbor reads.
    Ordered {
        leading: Option<usize>,
        aspect: SchemaAspectId,
        fields: &'static [u16],
        row: &'static [worth_query_decl::FieldDecl],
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
            IndexKind::GroupSum {
                owner,
                bucket,
                amount,
                unit,
            } => {
                let Some(super::ClassSide::Child { owner: class, .. }) = layout.class else {
                    return Err(unsupported("a group requires a co-disclosed child"));
                };
                let sources = [
                    layout.aspect_of(usize::from(owner))?,
                    layout.aspect_of(usize::from(bucket))?,
                    layout.aspect_of(usize::from(amount))?,
                ];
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
                        .install_index(builder, AspectDecl::field(aspect, table, policy))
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
                    .install_index(builder, AspectDecl::fields(aspect, table, &[policy; 2]))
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
                        builder =
                            joined.install_index(builder, AspectDecl::field(aspect, table, policy));
                        aspect
                    }
                    (Some(_), _) => {
                        return Err(unsupported("an extractor reads exactly one field"))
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
                    None => elements(keys),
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
                .is_some_and(|d| d.is_derived() || d.formula().is_some())
        };
        let derived_input = match index.kind() {
            IndexKind::Ordered { fields } => fields.iter().copied().any(derived),
            IndexKind::Interval { start, end } => derived(start) || derived(end),
            IndexKind::Spatial { field, partition } => {
                derived(field) || partition.is_some_and(derived)
            }
            IndexKind::GroupSum { .. }
            | IndexKind::Bm25 { .. }
            | IndexKind::Each { .. }
            | IndexKind::Postings { .. } => false,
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

/// Physical slots already bind projections, extractors and units. They lose
/// logical names, shared leading keys and distinctions like u32 versus u64
/// that map to the same stored value kind.
fn bind_definition(
    hash: Derivation,
    index: &Declared,
    layout: &EntityLayout,
) -> Result<Derivation, Error> {
    // Declared names are nonempty. An empty frame identifies a shared
    // unique probe whose identity is the entity and ordered fields below.
    let hash = hash
        .framed(index.declared_name().unwrap_or_default().as_bytes())
        .framed(index.on().as_bytes());
    let bind = |mut hash: Derivation, keys: &[u16]| {
        hash = hash.u64(usize_to_u64(keys.len()));
        for &key in keys {
            let field = layout
                .fields
                .get(usize::from(key))
                .ok_or(Error::Undeclared { name: index.name() })?;
            hash = hash
                .framed(field.name().as_bytes())
                .u64(field.identity().identity_tag());
        }
        Ok(hash)
    };
    match index.kind() {
        IndexKind::Ordered { fields } => bind(hash.fixed(&[0]), fields),
        IndexKind::Spatial {
            field,
            partition: None,
        } => bind(hash.fixed(&[1]), &[field]),
        IndexKind::Spatial {
            field,
            partition: Some(key),
        } => bind(hash.fixed(&[1]), &[field, key]),
        IndexKind::Bm25 { fields, rank, .. } => {
            let hash = bind(hash.fixed(&[2]), fields)?;
            match rank {
                RankOrder::Relevance => Ok(hash.fixed(&[0])),
                RankOrder::RelevanceThen { field } => bind(hash.fixed(&[1]), &[field]),
            }
        }
        IndexKind::Interval { start, end } => bind(hash.fixed(&[3]), &[start, end]),
        IndexKind::Postings { field, .. } => bind(hash.fixed(&[4]), &[field]),
        IndexKind::Each { field, .. } => bind(hash.fixed(&[5]), &[field]),
        IndexKind::GroupSum {
            owner,
            bucket,
            amount,
            ..
        } => bind(hash.fixed(&[6]), &[owner, bucket, amount]),
    }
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
    .with_binding(extractor.binding())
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
