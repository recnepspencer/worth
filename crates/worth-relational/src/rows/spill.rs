//! A field as a row stores it: in the row, or spilled into the home's blob
//! store with a reference left in its place.
//!
//! A `Bytes` or `Text` field of [`SPILL_THRESHOLD_BYTES`] or more is spilled;
//! every shorter one, and every other kind, stays in the row. The field is
//! classified once, as it enters ([`super::StoredCell::from_values`]), and its
//! reference is the SHA-256 of its bytes, so two holders of one value agree
//! on its stored form whether either still has the bytes in memory. Equality,
//! merging and reachability read the reference; only a reader the field is
//! disclosed to loads the bytes ([`super::StoredCell::materialize`]).
//!
//! Nothing outside this crate builds a [`SpillRef`] or a [`StoredValue`]:
//! their fields are private and their constructors crate-private, so a
//! reference in a row always names bytes this crate classified or decoded.

use std::sync::{Arc, Weak};
use worth_id::usize_to_u64;
use worth_store::BlobStore;
use worth_value::{BlobRef, DecodeBudget, InlineBytes, Value, ValueKind};

use crate::kernel::{admit_stored_slot, classify_spill, SpillDisposition, MAX_STORED_BYTES};
use crate::pages::Pages;
use crate::Error;

/// A `Bytes` or `Text` field of at least this many bytes is stored out of
/// line. A protocol constant: two homes that disagreed on it would log one
/// write as different bytes.
pub const SPILL_THRESHOLD_BYTES: usize = crate::kernel::SPILL_THRESHOLD_BYTES;

const _: () = assert!(SPILL_THRESHOLD_BYTES == 16 * 1024);
const _: () = assert!(MAX_STORED_BYTES == DecodeBudget::STORED.bytes());

/// Index keys live whole in tree pages and must stay below the spill threshold.
pub(crate) fn key_over_budget() -> Error {
    Error::Value(worth_value::Error::OverBudget {
        what: "indexed key bytes",
        maximum: usize_to_u64(SPILL_THRESHOLD_BYTES - 1),
    })
}

/// Which kind of field a spilled reference stands for.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum SpillKind {
    Bytes = 0,
    Text = 1,
}

/// What a row holds in place of a spilled field: its kind and the blob of
/// its bytes, whose content digest and chunk root are both their SHA-256.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SpillRef {
    kind: SpillKind,
    blob: BlobRef,
}

impl SpillRef {
    pub fn kind(&self) -> SpillKind {
        self.kind
    }

    pub fn blob(&self) -> &BlobRef {
        &self.blob
    }

    /// A decoded reference, admitted only in the one form a spilled field
    /// has: at least the threshold long, within the stored budget, and
    /// named by one digest.
    pub(crate) fn admitted(kind: SpillKind, blob: BlobRef) -> Option<Self> {
        let length = usize::try_from(blob.length()).ok()?;
        let named = blob.content_digest() == blob.chunk_root();
        admit_stored_slot(true, true, length, named).then_some(Self { kind, blob })
    }
}

/// The reference to `bytes` under the id the blob store gives them.
pub(crate) fn blob_ref(bytes: &[u8]) -> BlobRef {
    let content = BlobStore::content_id(bytes).to_bytes();
    BlobRef::new(content, content, usize_to_u64(bytes.len()))
}

/// The kind and bytes of a field that spills once it is long enough.
fn spillable(value: &Value) -> Option<(SpillKind, &[u8])> {
    match value {
        Value::Bytes(bytes) => Some((SpillKind::Bytes, bytes.as_bytes())),
        Value::Text(text) => Some((SpillKind::Text, text.as_bytes())),
        Value::Bool(_)
        | Value::Int(_)
        | Value::UInt(_)
        | Value::Float(_)
        | Value::Decimal(_)
        | Value::BigInt(_)
        | Value::Date(_)
        | Value::Timestamp(_)
        | Value::Entity(_)
        | Value::Name(_)
        | Value::Blob(_)
        | Value::Secret(_)
        | Value::Stamp(_) => None,
    }
}

pub(super) fn disposition(value: &Value) -> SpillDisposition {
    let bytes = spillable(value).map(|(_, bytes)| bytes.len());
    classify_spill(bytes.is_some(), bytes.unwrap_or(0))
}

/// Whether `value` is stored in its row: the only inline form a codec admits.
pub(crate) fn stays_inline(value: &Value) -> bool {
    let bytes = spillable(value).map(|(_, bytes)| bytes.len());
    admit_stored_slot(false, bytes.is_some(), bytes.unwrap_or(0), true)
}

pub(super) fn too_large() -> Error {
    Error::Value(worth_value::Error::OverBudget {
        what: "stored field bytes",
        maximum: usize_to_u64(MAX_STORED_BYTES),
    })
}

/// One stored field.
#[derive(Clone, Debug)]
pub struct StoredValue(StoredValueInner);

#[derive(Clone, Debug)]
enum StoredValueInner {
    /// Shorter than the threshold, or of a kind that never spills.
    Inline(Value),
    /// Spilled, with the bytes still in memory.
    Resident { spill: SpillRef, value: Arc<Value> },
    /// A later decision in the same publication batch may read the row
    /// before the blob flush. Borrow the delta's allocation until then.
    /// Once that owner drops, only the durable reference can serve it.
    Cold {
        spill: SpillRef,
        pending: Weak<Value>,
    },
}

impl StoredValue {
    fn resident(value: Value) -> Self {
        match spillable(&value) {
            Some((kind, bytes)) => {
                let spill = SpillRef {
                    kind,
                    blob: blob_ref(bytes),
                };
                Self(StoredValueInner::Resident {
                    spill,
                    value: Arc::new(value),
                })
            }
            None => Self(StoredValueInner::Inline(value)),
        }
    }

    /// Classifies a field whose row bounds it. One beyond the stored budget
    /// stays as written, and no codec admits it.
    pub(super) fn bounded(value: Value) -> Self {
        match disposition(&value) {
            SpillDisposition::Spill => Self::resident(value),
            SpillDisposition::Inline | SpillDisposition::RejectTooLarge => {
                Self(StoredValueInner::Inline(value))
            }
        }
    }

    /// The field stored in its row, as a value.
    pub(super) fn of_inline(value: Value) -> Self {
        Self(StoredValueInner::Inline(value))
    }

    /// The value of a field stored in its row; a spilled one back as it is.
    pub(super) fn into_inline(self) -> Result<Value, Self> {
        match self.0 {
            StoredValueInner::Inline(value) => Ok(value),
            StoredValueInner::Resident { .. } | StoredValueInner::Cold { .. } => Err(self),
        }
    }

    /// A decoded inline field; `None` for one a writer would have spilled.
    pub(crate) fn inline_only(value: Value) -> Option<Self> {
        stays_inline(&value).then_some(Self(StoredValueInner::Inline(value)))
    }

    /// A spilled field as a page or a log record names it.
    pub(crate) fn cold(spill: SpillRef) -> Self {
        Self(StoredValueInner::Cold {
            spill,
            pending: Weak::new(),
        })
    }

    /// The blob this field keeps alive: an explicit blob field's, or the
    /// one a spilled field's bytes are in. Every walk that retains, copies
    /// or collects blobs asks this.
    pub fn held_blob(&self) -> Option<&BlobRef> {
        match &self.0 {
            StoredValueInner::Inline(value) => value.held_blob(),
            StoredValueInner::Resident { spill, .. } | StoredValueInner::Cold { spill, .. } => {
                Some(&spill.blob)
            }
        }
    }

    /// The field's kind, known without its bytes.
    pub fn value_kind(&self) -> ValueKind {
        match &self.0 {
            StoredValueInner::Inline(value) => value.kind(),
            StoredValueInner::Resident { spill, .. } | StoredValueInner::Cold { spill, .. } => {
                match spill.kind {
                    SpillKind::Bytes => ValueKind::Bytes,
                    SpillKind::Text => ValueKind::Text,
                }
            }
        }
    }

    /// The reference of a spilled field.
    pub fn spill(&self) -> Option<&SpillRef> {
        match &self.0 {
            StoredValueInner::Inline(_) => None,
            StoredValueInner::Resident { spill, .. } | StoredValueInner::Cold { spill, .. } => {
                Some(spill)
            }
        }
    }

    /// The value of a field stored in its row.
    pub(crate) fn inline(&self) -> Option<&Value> {
        match &self.0 {
            StoredValueInner::Inline(value) => Some(value),
            StoredValueInner::Resident { .. } | StoredValueInner::Cold { .. } => None,
        }
    }

    /// What stands for the field where its audience may not observe it:
    /// a spilled field's empty kind, so nothing of it is loaded or shown.
    pub(crate) fn withheld(&self) -> Result<Value, Error> {
        match &self.0 {
            StoredValueInner::Inline(value) => Ok(value.clone()),
            StoredValueInner::Resident { spill, .. } | StoredValueInner::Cold { spill, .. } => {
                Ok(match spill.kind {
                    SpillKind::Bytes => Value::Bytes(InlineBytes::try_new(Vec::new())?),
                    SpillKind::Text => Value::text(String::new()),
                })
            }
        }
    }

    /// The field's value while it is in memory.
    pub(super) fn held(&self) -> Option<&Value> {
        match &self.0 {
            StoredValueInner::Inline(value) => Some(value),
            StoredValueInner::Resident { value, .. } => Some(value),
            StoredValueInner::Cold { .. } => None,
        }
    }

    /// The field with its bytes in memory, read and checked when cold.
    pub(super) fn warm(&self, pages: &Pages) -> Result<Self, Error> {
        match &self.0 {
            StoredValueInner::Cold { spill, .. } => Ok(Self(StoredValueInner::Resident {
                spill: *spill,
                value: Arc::new(self.materialize(pages)?),
            })),
            StoredValueInner::Inline(_) | StoredValueInner::Resident { .. } => Ok(self.clone()),
        }
    }

    /// A spilled field's reference and bytes while they are in memory:
    /// what a sealing commit writes to the blob store.
    pub(crate) fn unflushed(&self) -> Option<(&SpillRef, &[u8])> {
        match &self.0 {
            StoredValueInner::Resident { spill, value } => {
                spillable(value).map(|(_, bytes)| (spill, bytes))
            }
            StoredValueInner::Inline(_) | StoredValueInner::Cold { .. } => None,
        }
    }

    /// The field's value. A cold field is read from the blob store and
    /// checked against its reference: its length, the stored budget, its
    /// digest and, for text, its encoding.
    pub(crate) fn materialize(&self, pages: &Pages) -> Result<Value, Error> {
        let spill = match &self.0 {
            StoredValueInner::Inline(value) => return Ok(value.clone()),
            StoredValueInner::Resident { value, .. } => return Ok((**value).clone()),
            StoredValueInner::Cold { spill, pending } => {
                if let Some(value) = pending.upgrade() {
                    return Ok((*value).clone());
                }
                spill
            }
        };
        let bytes = pages.blob(&spill.blob)?;
        let named = blob_ref(&bytes) == spill.blob;
        if !admit_stored_slot(true, true, bytes.len(), named) {
            return Err(Error::Corrupt("a spilled field differs from its reference"));
        }
        Ok(match spill.kind {
            SpillKind::Bytes => Value::Bytes(InlineBytes::try_new(bytes)?),
            SpillKind::Text => Value::text(
                String::from_utf8(bytes)
                    .map_err(|_| Error::Corrupt("a spilled text field is not UTF-8"))?,
            ),
        })
    }
}

/// Two fields are equal when their values are. Classification is by length
/// alone and a reference is the digest of the bytes, so an inline field
/// never equals a spilled one and two spilled fields are equal exactly when
/// their references are, whichever of them still holds its bytes.
impl PartialEq for StoredValue {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (StoredValueInner::Inline(a), StoredValueInner::Inline(b)) => a == b,
            (
                StoredValueInner::Resident { spill: a, .. }
                | StoredValueInner::Cold { spill: a, .. },
                StoredValueInner::Resident { spill: b, .. }
                | StoredValueInner::Cold { spill: b, .. },
            ) => a == b,
            (
                StoredValueInner::Inline(_),
                StoredValueInner::Resident { .. } | StoredValueInner::Cold { .. },
            )
            | (
                StoredValueInner::Resident { .. } | StoredValueInner::Cold { .. },
                StoredValueInner::Inline(_),
            ) => false,
        }
    }
}

impl Eq for StoredValue {}

impl super::StoredCell {
    /// The same cell without the bytes held by the publishing delta. Keep
    /// inline siblings and the exact spill references, including their kind.
    pub(crate) fn released(&self) -> Option<Self> {
        self.unflushed().next()?;
        Some(Self::from_slots(
            self.slots()
                .map(|slot| match &slot.0 {
                    StoredValueInner::Resident { spill, value } => {
                        StoredValue(StoredValueInner::Cold {
                            spill: *spill,
                            pending: Arc::downgrade(value),
                        })
                    }
                    StoredValueInner::Inline(_) | StoredValueInner::Cold { .. } => slot,
                })
                .collect(),
        ))
    }
}
