//! Synthetic projections: what a row's own fields project into for the
//! spine's constraints and indexes — a uniqueness key's digest, several
//! texts joined, an interval's two bounds, a box's grid corners. Each is a
//! tracked derived output of its source field aspects, so the spine settles
//! it from the final rows of every commit, merge, pick, revert and gesture
//! adoption, and only then moves the unique claims and index entries that
//! read it. A write never stores one, and a merge merges only its sources:
//! two branches completing one key between them, or editing its parts
//! apart, land the key the merged fields make.

use worth_id::{Derivation, Domain, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, Observed, ProducerDefect, ProducerLabel,
    ProducerStop, Reach, SchemaBuilder,
};
use worth_value::{encode_column, RawBytes, Value};

use super::entity::{EntityLayout, FieldSlot};
use super::formula::value;
use super::spatial::corners;

/// What one synthetic aspect projects from its row.
#[derive(Clone, Debug)]
pub(crate) enum Projection {
    /// A uniqueness key: the digest of its fields and, for an owned key,
    /// of the parent the owner aspect names. A key with an absent part has
    /// no row, so absent values never collide.
    Key {
        fields: Vec<FieldSlot>,
        parent: Option<SchemaAspectId>,
    },
    /// The text fields joined, for a text index over several fields.
    Joined(Vec<FieldSlot>),
    /// The full lexicographic key, omitted when any component is absent.
    Ordered(Vec<FieldSlot>),
    /// An interval index's two bound fields, side by side.
    Interval([FieldSlot; 2]),
    /// A box as six integer grid corners, followed by the optional equality key.
    Corners { fields: Vec<FieldSlot>, axes: u8 },
}

impl Projection {
    /// The same field order drives tracked reads and durable index identity.
    fn fields(&self) -> &[FieldSlot] {
        match self {
            Self::Key { fields, .. } | Self::Joined(fields) | Self::Ordered(fields) => fields,
            Self::Interval(bounds) => bounds,
            Self::Corners { fields, .. } => fields,
        }
    }

    fn parent(&self) -> Option<SchemaAspectId> {
        match self {
            Self::Key { parent, .. } => *parent,
            Self::Ordered(_) | Self::Joined(_) | Self::Interval(_) | Self::Corners { .. } => None,
        }
    }

    pub(super) fn install_index(
        self,
        index: &'static str,
        builder: SchemaBuilder,
        aspect: AspectDecl,
    ) -> SchemaBuilder {
        let output = aspect.id();
        let inputs: Box<[_]> = self.fields().iter().map(|slot| slot.aspect).collect();
        let decode: fn(&Value, u8) -> Option<([f64; 3], [f64; 3])> = super::bounds;
        let spatial_axes = match &self {
            Self::Corners { axes, .. } => Some((*axes, decode)),
            Self::Key { .. } | Self::Ordered(_) | Self::Joined(_) | Self::Interval(_) => None,
        };
        // The same fixed-input producer feeds the draft index and the sealed graph.
        let projection = DerivedDecl::new(output, &inputs, move |_, cells| {
            let parts = self
                .fields()
                .iter()
                .zip(cells)
                .map(|(slot, cell)| slot.value(cell.unwrap_or_default()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(codec)?;
            Ok(self
                .project_values(parts, None)?
                .map_or(DerivedOutput::Absent, DerivedOutput::Inline))
        })
        .labelled(label(index));
        builder
            .aspect(aspect.projected_from(inputs, spatial_axes))
            .derived(projection)
    }

    /// Observations are part of the durable producer plan. Preserve the
    /// tracked-only plan for ordinary keys. A linked pick can reach a key
    /// directly, or through a standing or a fixed derived expression.
    fn key_inputs(&self, layout: &EntityLayout) -> Vec<SchemaAspectId> {
        let linked = |field: &worth_query_decl::lowering::FieldDecl| {
            matches!(field.pick(), Some((_, _, Some(_))))
        };
        let needs_fence = self.fields().iter().any(|slot| {
            layout
                .field_of(slot.aspect)
                .and_then(|index| layout.fields.get(index))
                .is_some_and(|field| {
                    linked(field) || field.is_derived() && layout.fields.iter().any(linked)
                })
        });
        if !needs_fence {
            return Vec::new();
        }
        self.fields()
            .iter()
            .map(|slot| slot.aspect)
            .chain(self.parent())
            .collect()
    }

    /// Settle the unique or owned key from its row.
    pub(super) fn settled_into(self, layout: &EntityLayout, aspect: SchemaAspectId) -> DerivedDecl {
        let inputs = self.key_inputs(layout);
        let mut key = DerivedDecl::tracked(aspect, move |reads, row| {
            Ok(match self.project(reads, row)? {
                Some(fields) => DerivedOutput::Inline(fields),
                None => DerivedOutput::Absent,
            })
        })
        .labelled(label(layout.name));
        for input in inputs {
            key = key.observes(Observed::Aspect(input), Reach::Settled);
        }
        key
    }

    /// The projection of `row`, reading every source, or `None` when it
    /// projects to nothing.
    fn project(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        row: EntityId,
    ) -> Result<Option<Vec<Value>>, ProducerStop> {
        let parts = self
            .fields()
            .iter()
            .map(|slot| value(reads, row, Some(slot)))
            .collect::<Result<Vec<_>, _>>()?;
        let parent = self
            .parent()
            .map(|owner| reads.get(row, owner))
            .transpose()?;
        Ok(self.project_values(parts, parent.as_ref().map(|cell| cell.as_deref()))?)
    }

    fn project_values(
        &self,
        parts: Vec<Option<Value>>,
        parent: Option<Option<&[Value]>>,
    ) -> Result<Option<Vec<Value>>, ProducerDefect> {
        Ok(match self {
            Self::Key { .. } => digest(parent, &parts)?,
            Self::Ordered(_) => {
                let Some(parts) = parts.into_iter().collect::<Option<Vec<_>>>() else {
                    return Ok(None);
                };
                Some(vec![ordered_value(&parts).ok_or(ProducerDefect::Codec)?])
            }
            Self::Joined(_) => {
                let texts: Vec<String> = parts
                    .into_iter()
                    .filter_map(|value| match value {
                        Some(Value::Text(text)) => Some(text.to_string()),
                        _ => None,
                    })
                    .collect();
                (!texts.is_empty()).then(|| vec![Value::text(texts.join("\n"))])
            }
            Self::Interval(_) => match parts.as_slice() {
                [Some(start), Some(end)] => Some(vec![start.clone(), end.clone()]),
                _ => None,
            },
            Self::Corners { axes, .. } => corners(parts, *axes),
        })
    }
}

fn label(producer: &'static str) -> ProducerLabel {
    ProducerLabel {
        producer,
        field: None,
    }
}

/// A stored cell or a key this build cannot read or encode.
pub(super) fn codec<E>(_: E) -> ProducerDefect {
    ProducerDefect::Codec
}

/// The digest of a key's `parts`, after the parent an owned key's owner
/// cell names (`Some` for an owned key); `None` while any part is absent.
fn digest(
    parent: Option<Option<&[Value]>>,
    parts: &[Option<Value>],
) -> Result<Option<Vec<Value>>, ProducerDefect> {
    let mut hash = Derivation::new(Domain::Unique);
    if let Some(owner) = parent {
        let Some([parent @ Value::Entity(_)]) = owner else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(parent).map_err(codec)?.as_bytes());
    }
    for part in parts {
        let Some(value) = part else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(value).map_err(codec)?.as_bytes());
    }
    let digest = RawBytes::from_array(&hash.finish());
    Ok(Some(vec![Value::Bytes(digest)]))
}

/// Each tagged ordered encoding is self-delimiting, even for text and bytes.
pub fn ordered_value(parts: &[Value]) -> Option<Value> {
    if let [single] = parts {
        return Some(single.clone());
    }
    let mut bytes = Vec::new();
    for part in parts {
        bytes.extend(part.ordered_key()?);
    }
    RawBytes::try_new(bytes).ok().map(Value::Bytes)
}
