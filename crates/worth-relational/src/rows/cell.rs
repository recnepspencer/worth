//! What a row holds: its fields and the stamp of the commit that wrote them.

use std::sync::Arc;

use worth_id::{usize_to_u64, CommitSeq, EntityId, RecoveryEpoch, SchemaAspectId, Stamp};
use worth_ptree::Stamped;
use worth_value::{BlobRef, Value};

use super::bundle::EntityBundle;
use super::key::{RowKey, SystemCluster, RESERVED_CLUSTERS};
use super::spill::{disposition, too_large, SpillRef, StoredValue};
use crate::kernel::SpillDisposition;
use crate::pages::Pages;
use crate::Error;

/// An aspect's fields as a row stores them. Shared, so a fork or an index
/// copy never clones values. A cell none of whose fields is spilled is the
/// fields themselves; one with a spilled field holds each as a
/// [`StoredValue`].
#[derive(Clone, Debug)]
pub struct StoredCell(Repr);

#[derive(Clone, Debug)]
enum Repr {
    Inline(Arc<[Value]>),
    /// At least one field is spilled. `held` is every field's value while
    /// all of them are in memory.
    Spilled {
        slots: Arc<[StoredValue]>,
        held: Option<Arc<[Value]>>,
    },
}

/// The cell of `values`, for a row whose own layout bounds its fields.
pub fn cell(values: Vec<Value>) -> StoredCell {
    let spills = |value: &Value| disposition(value) == SpillDisposition::Spill;
    if !values.iter().any(spills) {
        return StoredCell(Repr::Inline(Arc::from(values)));
    }
    let slots = values.iter().cloned().map(StoredValue::bounded).collect();
    let held = Some(Arc::from(values));
    StoredCell(Repr::Spilled { slots, held })
}

impl StoredCell {
    /// Classifies every field of a row an application or a producer wrote.
    pub(crate) fn from_values(values: Vec<Value>) -> Result<Self, Error> {
        let rejected = |value: &Value| disposition(value) == SpillDisposition::RejectTooLarge;
        match values.iter().any(rejected) {
            true => Err(too_large()),
            false => Ok(cell(values)),
        }
    }

    /// The cell of `slots`, each already classified.
    pub(crate) fn from_slots(slots: Vec<StoredValue>) -> Self {
        if slots.iter().any(|slot| slot.spill().is_some()) {
            return CellFields::Spilled(slots).into_cell();
        }
        let mut fields = CellFields::Inline(Vec::with_capacity(slots.len()));
        slots.into_iter().for_each(|slot| fields.push(slot));
        fields.into_cell()
    }

    /// The cell as an additive set stores it: its members in ascending
    /// order of their stored images, the one order every writer and every
    /// merge keeps, so a merged set and the same set written again are one
    /// cell. A spilled member is ordered by its reference, never read.
    pub(crate) fn into_set(self) -> Result<Self, Error> {
        let mut keyed = Vec::with_capacity(self.len());
        for slot in self.slots() {
            keyed.push((slot.image()?, slot));
        }
        match keyed
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a.0 <= b.0))
        {
            true => Ok(self),
            false => Ok(Self::set_of(keyed)),
        }
    }

    /// The set cell of members keyed by their stored images.
    pub(crate) fn set_of(mut keyed: Vec<(Vec<u8>, StoredValue)>) -> Self {
        keyed.sort_by(|left, right| left.0.cmp(&right.0));
        Self::from_slots(keyed.into_iter().map(|(_, slot)| slot).collect())
    }

    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Inline(values) => values.len(),
            Repr::Spilled { slots, .. } => slots.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The fields in place, when none is spilled. Every row whose layout
    /// keeps its fields short is matched through this.
    pub fn inline(&self) -> Option<&[Value]> {
        match &self.0 {
            Repr::Inline(values) => Some(values),
            Repr::Spilled { .. } => None,
        }
    }

    /// The fields in place. A cell with a cold field has none to lend: a
    /// row of relational's own is read with its fields in memory
    /// ([`Atom::read`]), and an application row's reader materializes it.
    pub fn fields(&self) -> Result<&[Value], Error> {
        match &self.0 {
            Repr::Inline(values) => Ok(values),
            Repr::Spilled { held, .. } => held
                .as_deref()
                .ok_or(Error::Schema("a spilled field is read without its blob")),
        }
    }

    /// Whether a spilled field's value is not in memory.
    pub(crate) fn cold(&self) -> bool {
        matches!(&self.0, Repr::Spilled { held: None, .. })
    }

    /// Field `at`, as stored.
    pub fn slot(&self, at: usize) -> Option<StoredValue> {
        match &self.0 {
            Repr::Inline(values) => values.get(at).cloned().map(StoredValue::of_inline),
            Repr::Spilled { slots, .. } => slots.get(at).cloned(),
        }
    }

    /// Field `at` in place, unless it is spilled.
    pub fn field(&self, at: usize) -> Option<&Value> {
        match &self.0 {
            Repr::Inline(values) => values.get(at),
            Repr::Spilled { slots, .. } => slots.get(at).and_then(StoredValue::inline),
        }
    }

    /// Every field, as stored, in order.
    pub fn slots(&self) -> impl Iterator<Item = StoredValue> + '_ {
        (0..self.len()).filter_map(|at| self.slot(at))
    }

    /// Every entity a field names. An entity is never a spilled field.
    pub(crate) fn entities(&self) -> impl Iterator<Item = EntityId> + '_ {
        let named = |value: &Value| {
            if let Value::Entity(id) = value {
                Some(*id)
            } else {
                None
            }
        };
        (0..self.len()).filter_map(move |at| self.field(at).and_then(named))
    }

    /// The cell with every entity it names replaced by `renamed`'s answer.
    pub(crate) fn renamed(&self, renamed: impl Fn(EntityId) -> EntityId) -> Self {
        let rename = |slot: StoredValue| match slot.inline() {
            Some(Value::Entity(id)) => StoredValue::of_inline(Value::Entity(renamed(*id))),
            _ => slot,
        };
        Self::from_slots(self.slots().map(rename).collect())
    }

    fn spilled(&self) -> &[StoredValue] {
        match &self.0 {
            Repr::Inline(_) => &[],
            Repr::Spilled { slots, .. } => slots,
        }
    }

    /// Every blob the cell keeps alive, explicit or spilled.
    pub fn held_blobs(&self) -> impl Iterator<Item = &BlobRef> + '_ {
        let inline = self.inline().unwrap_or_default();
        (inline.iter().filter_map(Value::held_blob))
            .chain(self.spilled().iter().filter_map(StoredValue::held_blob))
    }

    /// Each spilled field whose bytes are still in memory.
    pub(crate) fn unflushed(&self) -> impl Iterator<Item = (&SpillRef, &[u8])> + '_ {
        self.spilled().iter().filter_map(StoredValue::unflushed)
    }

    /// Each spilled field's `(BlobId, bytes)` that has not yet been flushed to
    /// the blob store.
    pub fn unflushed_blobs(&self) -> impl Iterator<Item = (worth_store::BlobId, &[u8])> + '_ {
        self.unflushed().map(|(spill, bytes)| {
            (
                worth_store::BlobId::from_bytes(spill.blob().chunk_root()),
                bytes,
            )
        })
    }

    /// The fields' values, reading each cold field from the blob store. A
    /// cell whose fields are all in memory is shared, not copied.
    pub fn materialize(&self, pages: &Pages) -> Result<Arc<[Value]>, Error> {
        match &self.0 {
            Repr::Inline(values) => Ok(Arc::clone(values)),
            Repr::Spilled {
                held: Some(values), ..
            } => Ok(Arc::clone(values)),
            Repr::Spilled { slots, held: None } => {
                slots.iter().map(|slot| slot.materialize(pages)).collect()
            }
        }
    }

    /// The cell with every field in memory, as [`fields`](Self::fields)
    /// lends them. Pages that read no blobs leave a cold field cold.
    pub fn warm(&self, pages: &Pages) -> Result<Self, Error> {
        match &self.0 {
            Repr::Spilled { slots, held: None } if pages.reads_blobs() => {
                let warm: Result<Vec<_>, _> = slots.iter().map(|slot| slot.warm(pages)).collect();
                Ok(Self::from_slots(warm?))
            }
            Repr::Inline(_) | Repr::Spilled { .. } => Ok(self.clone()),
        }
    }

    /// Whether both cells are one allocation: equal without comparing.
    pub(crate) fn shares(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Inline(a), Repr::Inline(b)) => Arc::ptr_eq(a, b),
            (Repr::Spilled { slots: a, .. }, Repr::Spilled { slots: b, .. }) => Arc::ptr_eq(a, b),
            (Repr::Inline(_), Repr::Spilled { .. }) | (Repr::Spilled { .. }, Repr::Inline(_)) => {
                false
            }
        }
    }
}

/// A cell's fields as they are read, kept as values until one is spilled:
/// a cell with none is built from its values without a list of slots.
pub(super) enum CellFields {
    Inline(Vec<Value>),
    Spilled(Vec<StoredValue>),
}

impl CellFields {
    /// Appends the next field, as stored.
    pub(super) fn push(&mut self, slot: StoredValue) {
        match self {
            Self::Inline(values) => match slot.into_inline() {
                Ok(value) => values.push(value),
                Err(spilled) => {
                    let mut slots = Vec::with_capacity(values.capacity());
                    slots.extend(values.drain(..).map(StoredValue::of_inline));
                    slots.push(spilled);
                    *self = Self::Spilled(slots);
                }
            },
            Self::Spilled(slots) => slots.push(slot),
        }
    }

    pub(super) fn into_cell(self) -> StoredCell {
        match self {
            Self::Inline(values) => StoredCell(Repr::Inline(Arc::from(values))),
            Self::Spilled(slots) => {
                let held = slots.iter().map(|slot| slot.held().cloned()).collect();
                let slots = Arc::from(slots);
                StoredCell(Repr::Spilled { slots, held })
            }
        }
    }
}

/// A cell holds a spilled field exactly when one of its fields is long
/// enough to spill, so cells of different forms differ in a field.
impl PartialEq for StoredCell {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Inline(a), Repr::Inline(b)) => a == b,
            (Repr::Spilled { slots: a, .. }, Repr::Spilled { slots: b, .. }) => a == b,
            (Repr::Inline(_), Repr::Spilled { .. }) | (Repr::Spilled { .. }, Repr::Inline(_)) => {
                false
            }
        }
    }
}

impl Eq for StoredCell {}

/// One logical row: an aspect's fields and the stamp of the commit phase
/// that last wrote them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Atom {
    stamp: Stamp,
    cell: StoredCell,
}

impl Atom {
    pub(crate) fn new(stamp: Stamp, cell: StoredCell) -> Self {
        Self { stamp, cell }
    }

    /// The row at `key` as its typed reader takes it. A row of relational's
    /// own clusters has every spilled field in memory, because its decoder
    /// reads the fields in place; an application row stays as stored, and
    /// so does a memo row: only its reading needs the output, and comparing
    /// or retiring the row must not depend on a blob it may have lost.
    pub(super) fn read(
        key: &RowKey,
        version: (Stamp, &StoredCell),
        pages: &Pages,
    ) -> Result<Self, Error> {
        let (stamp, cell) = version;
        let stored = key.cluster() < RESERVED_CLUSTERS || key.cluster() == SystemCluster::Memo.id();
        let cell = match stored {
            true => cell.clone(),
            false => cell.warm(pages)?,
        };
        Ok(Self { stamp, cell })
    }

    pub fn stamp(&self) -> Stamp {
        self.stamp
    }
    pub fn authored(&self) -> bool {
        self.stamp.seq().get() & u64::from(Phase::MAX) == u64::from(AUTHORED)
    }
    pub fn cell(&self) -> &StoredCell {
        &self.cell
    }

    /// Transfer the fields when a point reader has finished with the stamp.
    pub(crate) fn into_cell(self) -> StoredCell {
        self.cell
    }

    /// Compare one version by stamp, then cell identity or value.
    pub(crate) fn same(&self, other: &Atom) -> bool {
        self.stamp == other.stamp && (self.cell.shares(&other.cell) || self.cell == other.cell)
    }
}

/// One entry of the row tree. A branch entity's application aspects share
/// one [`EntityBundle`] at its presence key; every other row (relational's
/// own clusters, home and volatile rows) is one cell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RowVersion {
    Cell { stamp: Stamp, cell: StoredCell },
    Bundle(Arc<EntityBundle>),
}

impl RowVersion {
    /// The fields this entry holds for `aspect`, lent in place: a cell's
    /// own, whatever the aspect, or the bundle's aspect.
    pub fn cell_of(&self, aspect: SchemaAspectId) -> Option<&StoredCell> {
        match self {
            Self::Cell { cell, .. } => Some(cell),
            Self::Bundle(bundle) => bundle.cell(aspect),
        }
    }
}

impl Stamped for RowVersion {
    fn stamp(&self) -> Stamp {
        match self {
            Self::Cell { stamp, .. } => *stamp,
            Self::Bundle(bundle) => bundle.newest(),
        }
    }

    fn atoms(&self) -> u64 {
        match self {
            Self::Cell { .. } => 1,
            Self::Bundle(bundle) => usize_to_u64(bundle.len()),
        }
    }
}

/// The phase of a commit that wrote a branch row. A commit writes its
/// authored rows in phase [`AUTHORED`], then the derived outputs settled
/// from them in phases starting at [`OUTPUTS`], so each has its own stamp and a
/// long-lived dependency graph can take each as its own commit.
pub(crate) type Phase = u16;

/// The phase of the rows an action writes itself.
pub const AUTHORED: Phase = 0;

/// First output phase. Scalar chains share one phase. Emitted subjects
/// settle over the fields published privately by the preceding phase.
pub(crate) const OUTPUTS: Phase = 1;

/// Reserved: the stamp a branch's dependency graph takes when a checkpoint
/// moves it onto the flushed copy of the same rows, after every phase of
/// its commit and before the next commit's first.
pub(crate) const REPOINTED: Phase = Phase::MAX;

/// A branch's own logical clock and a phase within that commit as a stamp.
/// Branch rows are stamped by the branch clock, never by the home's commit
/// sequence, so a branch's rows do not depend on what other branches
/// committed meanwhile; phases order the action's writes before its
/// outputs within one commit.
pub(crate) fn phase_stamp(clock: u64, phase: Phase) -> Stamp {
    Stamp::new(
        RecoveryEpoch::FIRST,
        CommitSeq::new(clock << Phase::BITS | u64::from(phase)),
    )
}
