//! Indexes the platform maintains from declared fields.

use worth_authz::FieldPolicy;

use crate::field::MergeLaw;
use crate::row::{FieldDecl, WorthRow};
use crate::Error;

/// How an index derives its keys from a row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexKind {
    /// One key per row: the declared fields in order.
    Ordered { fields: &'static [u16] },
    /// One key per row: the `[start, end]` interval of two fields of the
    /// same ordered type.
    Interval { start: u16, end: u16 },
    /// Many keys per row: the hierarchical-grid cells a box field covers,
    /// `levels` resolutions deep, so huge and tiny boxes both stay precise.
    Spatial { field: u16, levels: u8 },
    /// Many keys per row: the terms of text fields, ranked by BM25 within
    /// each disclosure scope so statistics never cross what an audience may
    /// see.
    Bm25 { fields: &'static [u16] },
    /// Many keys per row: each element of a set field, or each key of a map.
    Each { field: u16 },
}

impl IndexKind {
    /// Whether one row contributes many keys.
    pub const fn is_multikey(&self) -> bool {
        matches!(
            self,
            Self::Spatial { .. } | Self::Bm25 { .. } | Self::Each { .. }
        )
    }
}

/// The declaration of one index over the rows of an entity or record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexDecl {
    name: &'static str,
    on: &'static str,
    kind: IndexKind,
}

impl IndexDecl {
    pub const fn new(name: &'static str, on: &'static str, kind: IndexKind) -> Self {
        Self { name, on, kind }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The indexed entity or record.
    pub const fn on(&self) -> &'static str {
        self.on
    }

    pub const fn kind(&self) -> IndexKind {
        self.kind
    }

    /// Checks every key field against the shape its index kind needs.
    pub(crate) fn validate(&self, fields: &[FieldDecl]) -> Result<(), Error> {
        let field = |index: u16| {
            fields.get(usize::from(index)).ok_or_else(|| {
                Error::invalid(
                    self.name,
                    "an index key names a field the entity does not declare",
                )
            })
        };
        match self.kind {
            IndexKind::Ordered { fields: keys } | IndexKind::Bm25 { fields: keys }
                if keys.is_empty() =>
            {
                Err(Error::invalid(
                    self.name,
                    "an index needs at least one key field",
                ))
            }
            IndexKind::Ordered { fields: keys } => {
                keys.iter().try_for_each(|&key| self.orderable(field(key)?))
            }
            IndexKind::Interval { start, end } => {
                let (start, end) = (field(start)?, field(end)?);
                self.orderable(start)?;
                self.orderable(end)?;
                if start.shape().kind() != end.shape().kind() {
                    return Err(Error::invalid(
                        self.name,
                        "interval start and end fields must have the same type",
                    ));
                }
                Ok(())
            }
            IndexKind::Spatial { field: key, levels } => {
                if field(key)?.shape().spatial_dimensions().is_none() {
                    return Err(Error::invalid(
                        self.name,
                        "a spatial index keys a SpatialBox<D> field",
                    ));
                }
                if !(1..=32).contains(&levels) {
                    return Err(Error::invalid(
                        self.name,
                        "a spatial grid has 1 to 32 levels",
                    ));
                }
                Ok(())
            }
            IndexKind::Bm25 { fields: keys } => keys.iter().try_for_each(|&key| {
                let text = field(key)?;
                if !text.shape().is_text() || text.shape().policy() == FieldPolicy::Secret {
                    return Err(Error::invalid(
                        self.name,
                        "a BM25 index ranks BoundedString<N> fields that are not secret",
                    ));
                }
                Ok(())
            }),
            IndexKind::Each { field: key } => {
                if !field(key)?.shape().is_multikey() {
                    return Err(Error::invalid(
                        self.name,
                        "an `each` index keys a BTreeSet or BTreeMap field",
                    ));
                }
                Ok(())
            }
        }
    }

    fn orderable(&self, field: &FieldDecl) -> Result<(), Error> {
        let shape = field.shape();
        if !shape.is_key()
            || shape.merge() == MergeLaw::DeltaSum
            || shape.policy() == FieldPolicy::Secret
        {
            return Err(Error::invalid(
                self.name,
                format!(
                    "field `{}` cannot be an ordered key; keys are integers, dates, timestamps, names, entity references, BoundedString<N> or InlineBytes<N>",
                    field.name()
                ),
            ));
        }
        Ok(())
    }
}

/// An index over rows of [`WorthIndex::On`].
// v2-guard: law-trait
pub trait WorthIndex: 'static {
    type On: WorthRow;
    const INDEX: IndexDecl;
}
