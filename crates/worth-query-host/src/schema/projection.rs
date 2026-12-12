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
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, SchemaBuilder, Unproduced,
};
use worth_value::{encode_column, InlineBytes, Value};

use super::entity::FieldSlot;
use super::formula::{refused, value};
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
    /// An interval index's two bound fields, side by side.
    Interval([FieldSlot; 2]),
    /// A `SpatialBox` field of `axes` axes as six integer grid corners.
    Corners { field: FieldSlot, axes: u8 },
}

impl Projection {
    /// The same field order drives tracked reads and durable index identity.
    fn fields(&self) -> &[FieldSlot] {
        match self {
            Self::Key { fields, .. } | Self::Joined(fields) => fields,
            Self::Interval(bounds) => bounds,
            Self::Corners { field, .. } => std::slice::from_ref(field),
        }
    }

    pub(super) fn install_index(self, builder: SchemaBuilder, aspect: AspectDecl) -> SchemaBuilder {
        let output = aspect.id();
        let inputs = self.fields().iter().map(|slot| slot.aspect).collect();
        let spatial_axes = match &self {
            Self::Corners { axes, .. } => Some(*axes),
            Self::Key { .. } | Self::Joined(_) | Self::Interval(_) => None,
        };
        builder
            .aspect(aspect.projected_from(inputs, spatial_axes))
            .derived(self.settled_into(output))
    }

    /// The spine's derived output keeping `aspect` this projection of its
    /// row.
    pub(crate) fn settled_into(self, aspect: SchemaAspectId) -> DerivedDecl {
        DerivedDecl::tracked(aspect, move |reads, row| {
            Ok(match self.project(reads, row)? {
                Some(fields) => DerivedOutput::Inline(fields),
                None => DerivedOutput::Absent,
            })
        })
    }

    /// The projection of `row`, reading every source, or `None` when it
    /// projects to nothing.
    fn project(
        &self,
        reads: &mut DerivedReads<'_, '_>,
        row: EntityId,
    ) -> Result<Option<Vec<Value>>, Unproduced> {
        let mut parts = self
            .fields()
            .iter()
            .map(|slot| value(reads, row, Some(slot)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(match self {
            Self::Key { parent, .. } => {
                let parent = match parent {
                    Some(owner) => Some(reads.get(row, *owner)?),
                    None => None,
                };
                digest(parent.as_ref().map(|cell| cell.as_deref()), &parts)?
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
            Self::Corners { axes, .. } => parts
                .pop()
                .flatten()
                .and_then(|value| corners(&value, *axes)),
        })
    }
}

/// The digest of a key's `parts`, after the parent an owned key's owner
/// cell names (`Some` for an owned key); `None` while any part is absent.
fn digest(
    parent: Option<Option<&[Value]>>,
    parts: &[Option<Value>],
) -> Result<Option<Vec<Value>>, Unproduced> {
    let mut hash = Derivation::new(Domain::Unique);
    if let Some(owner) = parent {
        let Some([parent @ Value::Entity(_)]) = owner else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(parent).map_err(refused)?.as_bytes());
    }
    for part in parts {
        let Some(value) = part else {
            return Ok(None);
        };
        hash = hash.framed(encode_column(value).map_err(refused)?.as_bytes());
    }
    let digest = InlineBytes::from_array(&hash.finish());
    Ok(Some(vec![Value::Bytes(digest)]))
}
