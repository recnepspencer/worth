//! What a producer reads through: the branch's one paged row tree, every
//! read recorded by `worth-signal` as the exact dependency it creates. A
//! point read depends on the entity's directory row and the one aspect it
//! returns, present or absent: its entity's bundle entry, masked to that
//! aspect, so a write to the entity's other aspects never wakes it and a
//! pointer followed to another entity is tracked as precisely as a read of
//! the producer's own entity. A cluster scan depends on the whole
//! cluster's count and newest stamp, checked in O(log N) and found by key,
//! so a write elsewhere never wakes it.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_signal::{AspectMask, Pending, Reads, SourceId};
use worth_value::Value;

use worth_ptree::CountAndMaxStamp;

use super::DerivedOutput;
use crate::pages::PagedTreeStore;
use crate::rows::{
    aspect_key, aspect_of, directory_key, DirectoryRow, RowKey, RowVersion, Scope, NO_ITEM,
    RESERVED_CLUSTERS,
};

/// The paged row tree a producer reads.
pub(crate) type RowStore = PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>;
/// A producer's answer: its output, or why it refused its inputs.
pub(crate) type Produced = Result<DerivedOutput, String>;
type GraphReads<'g> = Reads<'g, RowKey, Produced, RowVersion, RowStore>;

/// Why a producer did not return an output.
///
/// A read that has to wait, or that hit a page the store could not load,
/// is returned with `?` and the graph settles or refuses for it; a
/// producer refuses its own inputs with [`Unproduced::refused`], which
/// refuses the commit with [`Error::Producer`](crate::Error::Producer).
#[derive(Debug)]
pub struct Unproduced(Fault);

#[derive(Debug)]
enum Fault {
    Pending(Pending),
    Refused(String),
}

impl Unproduced {
    /// The producer declines the inputs it read, for `reason`.
    pub fn refused(reason: impl Into<String>) -> Self {
        Self(Fault::Refused(reason.into()))
    }

    /// The output this stands for: a refusal is an output the commit
    /// refuses; a pending read is the graph's to resolve.
    pub(crate) fn into_output(self) -> Result<Produced, Pending> {
        match self.0 {
            Fault::Pending(pending) => Err(pending),
            Fault::Refused(reason) => Ok(Err(reason)),
        }
    }
}

impl From<Pending> for Unproduced {
    fn from(pending: Pending) -> Self {
        Self(Fault::Pending(pending))
    }
}

/// The aspect mask each schema aspect is interned at in one derived graph,
/// both ways: a read of a bundled row consumes only its aspect's bit, and a
/// settled read is persisted by the logical key its mask names.
#[derive(Clone, Debug, Default)]
pub(crate) struct AspectMasks {
    by_aspect: BTreeMap<SchemaAspectId, AspectMask>,
    by_mask: BTreeMap<AspectMask, SchemaAspectId>,
}

impl AspectMasks {
    pub(crate) fn insert(&mut self, aspect: SchemaAspectId, mask: AspectMask) {
        self.by_aspect.insert(aspect, mask);
        self.by_mask.insert(mask, aspect);
    }

    /// The tree entry a read of the logical row `key` loads and the
    /// aspects of it the read consumes: every aspect of an unbundled row,
    /// and of a bundled aspect the graph did not intern.
    pub(crate) fn physical(&self, key: &RowKey) -> (RowKey, AspectMask) {
        let mask = match key.bundled() {
            true => self.by_aspect.get(&key.aspect()).copied(),
            false => None,
        };
        (key.physical(), mask.unwrap_or(AspectMask::ALL))
    }

    /// The logical row a read of `physical` consuming `mask` stands for,
    /// if one does: a whole-bundle read names no one row.
    pub(crate) fn logical(&self, physical: &RowKey, mask: AspectMask) -> Option<RowKey> {
        match physical.bundled() {
            true => (*physical == physical.physical())
                .then(|| self.by_mask.get(&mask))
                .flatten()
                .map(|aspect| aspect_of(physical, *aspect)),
            false => (mask == AspectMask::ALL).then_some(*physical),
        }
    }
}

/// The tracked reads of one producer evaluation.
pub struct DerivedReads<'r, 'g> {
    reads: &'r mut GraphReads<'g>,
    source: SourceId,
    masks: &'r AspectMasks,
}

impl<'r, 'g> DerivedReads<'r, 'g> {
    pub(crate) fn new(
        reads: &'r mut GraphReads<'g>,
        source: SourceId,
        masks: &'r AspectMasks,
    ) -> Self {
        Self {
            reads,
            source,
            masks,
        }
    }

    /// Where `entity` lives on the branch, or `None` if it does not exist.
    fn placement(&mut self, entity: EntityId) -> Result<Option<DirectoryRow>, Unproduced> {
        self.tracked(&directory_key(entity))?
            .map(|cell| DirectoryRow::decode(&cell))
            .transpose()
            .map_err(|_| Unproduced::refused("an entity directory row does not decode"))
    }

    /// Whether `entity` exists on the branch.
    pub fn exists(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        Ok(self.placement(entity)?.is_some())
    }

    /// The fields of `aspect` of `entity`, or `None` when the entity or
    /// the aspect is absent. Either way the read is tracked, so the aspect
    /// appearing, changing or vanishing re-evaluates the producer, and
    /// nothing else of the entity does.
    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Arc<[Value]>>, Unproduced> {
        let Some(placement) = self.placement(entity)? else {
            return Ok(None);
        };
        self.tracked(&aspect_key(placement, entity, aspect))
    }

    /// The entity `aspect` of `entity` points to through its field
    /// `field`, if that field holds one.
    pub fn follow(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        field: usize,
    ) -> Result<Option<EntityId>, Unproduced> {
        Ok(self
            .get(entity, aspect)?
            .and_then(|fields| match fields.get(field) {
                Some(Value::Entity(target)) => Some(*target),
                _ => None,
            }))
    }

    /// A tracked scan of `range` showing `each` every row key: one range
    /// dependency on its count and newest stamp, recorded even when the
    /// range is empty, so a row appearing in it re-evaluates the reader.
    pub(crate) fn scan_keys(
        &mut self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &[Value]),
    ) -> Result<u64, Unproduced> {
        let start = range.start().physical();
        Ok(self
            .reads
            .scan(self.source, &start..=range.end(), |key, row| match row {
                RowVersion::Cell { cell, .. } if range.contains(key) => each(key, cell),
                RowVersion::Cell { .. } => {}
                RowVersion::Bundle(bundle) => {
                    for (aspect, atom) in bundle.atoms() {
                        let logical = aspect_of(key, aspect);
                        if range.contains(&logical) {
                            each(&logical, atom.cell());
                        }
                    }
                }
            })?)
    }

    /// A tracked read of the logical row at `key`, present or absent,
    /// consuming only that row of its tree entry.
    pub(crate) fn tracked(&mut self, key: &RowKey) -> Result<Option<Arc<[Value]>>, Unproduced> {
        let (physical, mask) = self.masks.physical(key);
        let row = self.reads.row(self.source, &physical, mask)?;
        Ok(row.and_then(|row| row.cell_of(key.aspect()).map(Arc::clone)))
    }

    /// Calls `each` with every entity of `cluster` holding `aspect`, in
    /// entity order, and answers how many there were. The scan records one
    /// dependency on the whole cluster, however many rows it holds: a write
    /// inside the cluster re-evaluates the producer, a write outside it
    /// never does, and checking it costs one O(log N) range summary.
    pub fn scan_cluster(
        &mut self,
        cluster: u64,
        aspect: SchemaAspectId,
        mut each: impl FnMut(EntityId, &[Value]),
    ) -> Result<u64, Unproduced> {
        if cluster >= RESERVED_CLUSTERS {
            return Err(Unproduced::refused(
                "relational's own clusters are not scanned",
            ));
        }
        let range = RowKey::cluster_range(Scope::Branch, cluster);
        let mut matched = 0;
        self.reads
            .scan(self.source, range.start()..=range.end(), |key, row| {
                if key.item() == NO_ITEM
                    && let RowVersion::Bundle(bundle) = row
                    && let Some(cell) = bundle.cell(aspect)
                {
                    matched += 1;
                    each(key.entity(), cell);
                }
            })?;
        Ok(matched)
    }
}
