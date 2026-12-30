//! Indexes the platform maintains from declared fields.

use worth_authz::FieldPolicy;
use worth_value::ValueKind;

use super::extract::{ExtractorDecl, RankOrder};
use worth_value::MergeLaw;

use crate::field::ElementKeys;
use crate::names::check_name;
use crate::row::{FieldDecl, WorthRow};
use crate::Error;

/// How an index derives its keys from a row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexKind {
    /// Count and exact signed sum within an owner's bucket, in a fixed unit.
    GroupSum {
        owner: u16,
        bucket: u16,
        amount: u16,
        unit: &'static str,
    },
    /// One key per row: the declared fields in order.
    Ordered { fields: &'static [u16] },
    /// One key per row: the `[start, end]` interval of two fields of the
    /// same ordered type.
    Interval { start: u16, end: u16 },
    /// A hierarchical grid over a box field. An optional equality field
    /// selects an independent grid for each distinct key.
    Spatial { field: u16, partition: Option<u16> },
    /// Many keys per row: the terms of text fields (or, with an
    /// extractor, the terms it yields from one text, bytes or blob field),
    /// ranked by BM25 within each disclosure scope so statistics never
    /// cross what an audience may see, and returned in `rank` order.
    Bm25 {
        fields: &'static [u16],
        extractor: Option<ExtractorDecl>,
        rank: RankOrder,
    },
    /// Many keys per row: each element of a set field, or each key of a map,
    /// read as the field's declared element type.
    Each { field: u16, keys: ElementKeys },
    /// Many keys per row: the keys an extractor computes from one text,
    /// bytes or blob field, such as trigrams for `grep`.
    Postings {
        field: u16,
        extractor: ExtractorDecl,
    },
}

impl IndexKind {
    /// Whether one row contributes many keys.
    pub const fn is_multikey(&self) -> bool {
        matches!(
            self,
            Self::Spatial { .. } | Self::Bm25 { .. } | Self::Each { .. } | Self::Postings { .. }
        )
    }
}

/// The declaration of one index over the rows of an entity or record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexDecl {
    name: IndexName,
    on: &'static str,
    kind: IndexKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IndexName {
    Declared(&'static str),
    RequestingQuery(&'static str),
}

impl IndexDecl {
    pub const fn new(name: &'static str, on: &'static str, kind: IndexKind) -> Self {
        Self {
            name: IndexName::Declared(name),
            on,
            kind,
        }
    }

    pub(crate) fn unique_probe(
        query: &'static str,
        on: &'static str,
        fields: &'static [u16],
    ) -> Self {
        Self {
            name: IndexName::RequestingQuery(query),
            on,
            kind: IndexKind::Ordered { fields },
        }
    }

    /// Lookup label used by query plans, including the requesting query for a shared probe.
    pub const fn name(&self) -> &'static str {
        match self.name {
            IndexName::Declared(name) | IndexName::RequestingQuery(name) => name,
        }
    }

    /// Persisted name of an explicit or field index. An implicit probe is
    /// identified solely by its entity and ordered key fields.
    pub const fn declared_name(&self) -> Option<&'static str> {
        match self.name {
            IndexName::Declared(name) => Some(name),
            IndexName::RequestingQuery(_) => None,
        }
    }

    /// The indexed entity or record.
    pub const fn on(&self) -> &'static str {
        self.on
    }

    pub const fn kind(&self) -> IndexKind {
        self.kind
    }

    /// Index probes observe the projected keys even on a miss.
    pub fn labels_declared(&self, row: &[FieldDecl], labels: &[crate::FieldId]) -> bool {
        let allowed = |i: u16| {
            !row.get(usize::from(i))
                .is_some_and(FieldDecl::contains_label)
                || labels.contains(&crate::FieldId::new(self.on, i))
        };
        match self.kind {
            IndexKind::Ordered { fields } => fields.iter().copied().all(allowed),
            IndexKind::Bm25 { fields, rank, .. } => {
                fields.iter().copied().all(allowed)
                    && match rank {
                        RankOrder::Relevance => true,
                        RankOrder::RelevanceThen { field } => allowed(field),
                    }
            }
            IndexKind::Interval { start, end } => allowed(start) && allowed(end),
            IndexKind::Each { field, .. } | IndexKind::Postings { field, .. } => allowed(field),
            IndexKind::Spatial { field, partition } => {
                allowed(field) && partition.is_none_or(allowed)
            }
            IndexKind::GroupSum {
                owner,
                bucket,
                amount,
                ..
            } => allowed(owner) && allowed(bucket) && allowed(amount),
        }
    }

    /// The leading key usable for ordered reads across all audiences.
    pub fn open_leading_key(&self, row: &[FieldDecl]) -> Option<usize> {
        let IndexKind::Ordered { fields } = self.kind else {
            return None;
        };
        let first = usize::from(*fields.first()?);
        fields
            .iter()
            .all(|&i| {
                row.get(usize::from(i))
                    .is_some_and(|f| f.shape().policy() == FieldPolicy::Open)
            })
            .then_some(first)
    }

    /// Checks every key field against the shape its index kind needs.
    pub(crate) fn validate(&self, entity: &crate::EntityDecl) -> Result<(), Error> {
        let fields = entity.field_decls();
        let invalid = |reason| Error::invalid(self.name(), reason);
        let field = |index: u16| {
            fields
                .get(usize::from(index))
                .ok_or_else(|| invalid("an index key names a field the entity does not declare"))
        };
        match self.kind {
            IndexKind::Ordered { fields: keys } | IndexKind::Bm25 { fields: keys, .. }
                if keys.is_empty() =>
            {
                Err(invalid("an index needs at least one key field"))
            }
            IndexKind::Ordered { fields: keys } => {
                keys.iter().try_for_each(|&key| self.orderable(field(key)?))
            }
            IndexKind::GroupSum {
                owner,
                bucket,
                amount,
                unit,
            } => {
                check_name(unit)?;
                let reference = field(owner)?;
                let numeric = [field(bucket)?, field(amount)?];
                let authored = |f: &FieldDecl| {
                    let shape = f.shape();
                    shape.policy() == FieldPolicy::Open
                        && !shape.is_optional()
                        && !shape.is_multikey()
                        && shape.merge() != MergeLaw::DeltaSum
                        && f.members().is_none()
                        && !f.is_derived()
                        && f.formula().is_none()
                };
                if bucket == amount
                    || !authored(reference)
                    || reference.shape().kind() != ValueKind::Entity
                    || reference
                        .shape()
                        .target()
                        .map(crate::field::reference_identity)
                        != Some(reference.identity())
                    || numeric.iter().any(|f| {
                        !authored(f)
                            || f.shape().kind() != ValueKind::Int
                            || f.identity() != <i64 as crate::FieldType>::IDENTITY
                    })
                {
                    return Err(invalid("group_sum requires an open owner reference and distinct required authored open i64 fields"));
                }
                if entity.scope() != crate::RowScope::Branch
                    || !entity.disclosure_owner().is_some_and(|class| {
                        class.via() == usize::from(owner)
                            && reference.shape().target() == Some(class.owner())
                    })
                {
                    return Err(invalid("group owner must be the disclosed_with reference"));
                }
                Ok(())
            }
            IndexKind::Interval { start, end } => {
                let (start, end) = (field(start)?, field(end)?);
                self.orderable(start)?;
                self.orderable(end)?;
                if !start.shape().same_key_type(end.shape()) {
                    return Err(invalid(
                        "interval start and end fields must have the same type",
                    ));
                }
                Ok(())
            }
            IndexKind::Spatial {
                field: key,
                partition,
            } => {
                if let Some(part) = partition {
                    self.orderable(field(part)?)?;
                }
                if field(key)?.shape().spatial_dimensions().is_none() {
                    return Err(invalid("a spatial index keys a SpatialBox<D> field"));
                }
                Ok(())
            }
            IndexKind::Bm25 {
                fields: keys,
                extractor,
                rank,
            } => {
                if let RankOrder::RelevanceThen { field: tie } = rank {
                    self.orderable(field(tie)?)?;
                }
                match (extractor, keys) {
                    (Some(extractor), [key]) => {
                        check_name(extractor.name())?;
                        self.extractable(field(*key)?)
                    }
                    (Some(_), _) => Err(invalid("a BM25 extractor reads exactly one field")),
                    (None, keys) => keys.iter().try_for_each(|&key| {
                        let text = field(key)?;
                        if !text.shape().is_text() || text.shape().policy() == FieldPolicy::Secret {
                            return Err(invalid("a BM25 index ranks BoundedString<N> fields that are not secret; give it an extractor to rank bytes or blob content"));
                        }
                        Ok(())
                    }),
                }
            }
            IndexKind::Postings {
                field: key,
                extractor,
            } => {
                check_name(extractor.name())?;
                self.extractable(field(key)?)
            }
            IndexKind::Each { field: key, keys } => {
                let collection = field(key)?;
                if !collection.shape().is_multikey() {
                    return Err(invalid("an `each` index keys a BTreeSet or BTreeMap field"));
                }
                if keys.identity() != collection.identity() {
                    return Err(invalid(
                        "an `each` index reads its field as the field's own type",
                    ));
                }
                Ok(())
            }
        }
    }

    /// An extractor reads text, inline bytes or a blob field, never a
    /// secret.
    fn extractable(&self, field: &FieldDecl) -> Result<(), Error> {
        let shape = field.shape();
        let content = match shape.kind() {
            ValueKind::Text | ValueKind::Blob => true,
            // Only InlineBytes<N> stores raw bytes; boxes, sets, maps and
            // binary values share the bytes kind but are encodings.
            ValueKind::Bytes => shape.is_key(),
            ValueKind::Bool
            | ValueKind::Int
            | ValueKind::UInt
            | ValueKind::Float
            | ValueKind::Decimal
            | ValueKind::BigInt
            | ValueKind::Date
            | ValueKind::Timestamp
            | ValueKind::Entity
            | ValueKind::Name
            | ValueKind::Secret
            | ValueKind::Stamp => false,
        };
        if !content || shape.policy() == FieldPolicy::Secret {
            return Err(Error::invalid(
                self.name(),
                format!(
                    "field `{}` cannot feed an extractor; extractors read BoundedString<N>, InlineBytes<N> or BlobField<T> fields that are not secret",
                    field.name()
                ),
            ));
        }
        Ok(())
    }

    fn orderable(&self, field: &FieldDecl) -> Result<(), Error> {
        let shape = field.shape();
        if !shape.is_key()
            || !shape.kind().is_ordered()
            || shape.merge() == MergeLaw::DeltaSum
            || shape.policy() == FieldPolicy::Secret
        {
            return Err(Error::invalid(
                self.name(),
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

/// The typed class link generated on a co-disclosed child.
// v2-guard: law-trait
pub trait ClassChild: crate::WorthEntity {
    type Owner: crate::WorthEntity;
    const VIA: u16;
}

/// A managed index measuring buckets of one co-disclosure class.
// v2-guard: law-trait
pub trait GroupIndex: WorthIndex {
    type Owner: crate::WorthEntity;
}
