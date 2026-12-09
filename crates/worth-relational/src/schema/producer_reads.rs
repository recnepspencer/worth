//! What a producer reads through: the branch's one paged row tree, every
//! read recorded by `worth-signal` as the exact dependency it creates. A
//! point read depends on the entity's directory row and the one aspect row
//! it returns, present or absent, so a pointer followed to another entity
//! is tracked as precisely as a read of the producer's own entity; a
//! cluster scan depends on the whole cluster's count and newest stamp,
//! checked in O(log N) and found by key, so a write elsewhere never wakes
//! it.

use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_signal::{AspectMask, Pending, Reads, SourceId};
use worth_value::Value;

use worth_ptree::CountAndMaxStamp;

use super::DerivedOutput;
use crate::pages::PagedTreeStore;
use crate::rows::{
    aspect_key, directory_key, DirectoryRow, RowKey, RowVersion, Scope, NO_ITEM, RESERVED_CLUSTERS,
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

/// The tracked reads of one producer evaluation.
pub struct DerivedReads<'r, 'g> {
    reads: &'r mut GraphReads<'g>,
    source: SourceId,
}

impl<'r, 'g> DerivedReads<'r, 'g> {
    pub(crate) fn new(reads: &'r mut GraphReads<'g>, source: SourceId) -> Self {
        Self { reads, source }
    }

    /// Where `entity` lives on the branch, or `None` if it does not exist.
    fn placement(&mut self, entity: EntityId) -> Result<Option<DirectoryRow>, Unproduced> {
        let row = self
            .reads
            .row(self.source, &directory_key(entity), AspectMask::ALL)?;
        row.map(|row| DirectoryRow::decode(row.cell()))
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
        let row = self.reads.row(
            self.source,
            &aspect_key(placement, entity, aspect),
            AspectMask::ALL,
        )?;
        Ok(row.map(|row| Arc::clone(row.cell())))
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
        Ok(self
            .reads
            .scan(self.source, range.start()..=range.end(), |key, row| {
                each(key, row.cell())
            })?)
    }

    /// A tracked read of the row at `key`, present or absent.
    pub(crate) fn tracked(&mut self, key: &RowKey) -> Result<Option<Arc<[Value]>>, Unproduced> {
        let row = self.reads.row(self.source, key, AspectMask::ALL)?;
        Ok(row.map(|row| Arc::clone(row.cell())))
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
                if key.aspect() == aspect && key.item() == NO_ITEM {
                    matched += 1;
                    each(key.entity(), row.cell());
                }
            })?;
        Ok(matched)
    }
}
