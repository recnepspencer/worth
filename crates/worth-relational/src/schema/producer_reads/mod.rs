//! What a producer reads through: the branch's one paged row tree, every
//! read recorded by `worth-signal` as the exact dependency it creates. The
//! graph keys rows logically: each aspect of an entity is its own key,
//! though the entity's bundle holds them all in one tree entry. A point
//! read depends on the entity's directory row and the one aspect it
//! returns, present or absent, so a write to the entity's other aspects
//! never wakes it, however many aspects the schema declares, and a pointer
//! followed to another entity is tracked as precisely as a read of the
//! producer's own entity. A cluster scan depends on the whole cluster's
//! count and newest stamp, checked in O(log N) and found by key, so a
//! write elsewhere never wakes it, and on the producers of the one aspect
//! it scans.
//!
//! A producer reads its subject entity and the entities disclosed with it
//! alone, and of them only the aspects whose fields its output may carry;
//! see [`disclosure`].
//!
//! A derived output is a key its producer produces: reading it, by point
//! or by scan, reads the producer's settled output, never the row an
//! earlier settlement left, so a chain of outputs settles in one pass.

mod disclosure;
mod rank;

use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_signal::{Pending, Reads, SourceId, SourceLayout};
use worth_value::Value;

use worth_ptree::CountAndMaxStamp;

use super::{DerivedOutput, Schema};
use crate::pages::PagedTreeStore;
use crate::rows::{
    aspect_key, aspect_of, directory_key, Cell, DirectoryRow, EntityBundle, RowKey, RowVersion,
    Scope, NO_ITEM, RESERVED_CLUSTERS,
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

/// How the graph keys the row tree: each row by its logical key, an
/// entity's aspects sharing its bundle entry, each stamped on its own.
pub(crate) fn row_layout() -> SourceLayout<RowKey, RowVersion> {
    SourceLayout::shared(RowKey::physical, part_stamp, |like, key| {
        like.aspect() == key.aspect()
    })
}

fn part_stamp(row: &RowVersion, key: &RowKey) -> Option<Stamp> {
    match row {
        RowVersion::Cell { stamp, .. } => Some(*stamp),
        RowVersion::Bundle(bundle) => bundle.stamp_of(key.aspect()),
    }
}

/// The tracked reads of one producer evaluation for its subject entity.
///
/// Its output is disclosed with the subject row, so it reads the subject
/// and, across entities, only the rows of the subject's co-disclosure
/// class with the same owner entity (see
/// [`SchemaBuilder::disclosed_with`](crate::SchemaBuilder::disclosed_with)):
/// any other entity reads exactly as one that does not exist, and a
/// cluster scan reads only the subject's own cluster. It reads an aspect
/// only when the output's field policies disclose no more than that
/// aspect's fields would: a read of any other aspect refuses the commit.
pub struct DerivedReads<'r, 'g> {
    reads: &'r mut GraphReads<'g>,
    source: SourceId,
    subject: EntityId,
    /// The aspect the output is written to.
    output: SchemaAspectId,
    schema: &'r Schema,
    /// The owner entity the subject is disclosed with, once read.
    discloser_of_subject: Option<Option<EntityId>>,
    // The first lookup records the directory dependency for this
    // evaluation. All the subject's other aspects share that placement.
    subject_placement: Option<Option<DirectoryRow>>,
    position: Option<rank::Position>,
    forward_read: bool,
}

impl<'r, 'g> DerivedReads<'r, 'g> {
    pub(crate) fn new(
        reads: &'r mut GraphReads<'g>,
        source: SourceId,
        (subject, output): (EntityId, SchemaAspectId),
        schema: &'r Schema,
    ) -> Self {
        Self {
            reads,
            source,
            subject,
            output,
            schema,
            discloser_of_subject: None,
            subject_placement: None,
            position: None,
            forward_read: false,
        }
    }

    /// Where `entity` lives on the branch, or `None` if it does not exist.
    fn placement(&mut self, entity: EntityId) -> Result<Option<DirectoryRow>, Unproduced> {
        if entity == self.subject
            && let Some(known) = self.subject_placement
        {
            return Ok(known);
        }
        let placement = self
            .tracked(&directory_key(entity))?
            .map(|cell| DirectoryRow::decode(&cell))
            .transpose()
            .map_err(|_| Unproduced::refused("an entity directory row does not decode"))?;
        if entity == self.subject {
            self.subject_placement = Some(placement);
        }
        Ok(placement)
    }

    /// Whether `entity` exists on the branch.
    pub fn exists(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        Ok(self.disclosed_with_subject(entity)? && self.placement(entity)?.is_some())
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
        self.admit_fields(aspect)?;
        if !self.disclosed_with_subject(entity)? {
            return Ok(None);
        }
        let Some(placement) = self.placement(entity)? else {
            return Ok(None);
        };
        if self.position.is_some() {
            let derived = self.schema.derived().iter().any(|d| d.output() == aspect);
            self.check_order(entity, placement, derived.then_some(aspect))?;
        }
        self.tracked(&aspect_key(placement, entity, aspect))
    }

    /// The settled value behind an output row, including bytes that will
    /// only reach the blob store when the transaction materializes. Missing
    /// and undisclosed entities both answer absent. A missing producer on
    /// an existing entity cannot supply an authoritative value.
    pub fn produced(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<&'g DerivedOutput>, Unproduced> {
        self.admit_fields(aspect)?;
        if !self.disclosed_with_subject(entity)? {
            return Ok(None);
        }
        let Some(place) = self.placement(entity)? else {
            return Ok(None);
        };
        self.check_order(entity, place, Some(aspect))?;
        let key = aspect_key(place, entity, aspect);
        match self.reads.producer_value(self.source, &key)? {
            Some(Ok(DerivedOutput::Absent)) => Ok(None),
            Some(Ok(output)) => Ok(Some(output)),
            Some(Err(reason)) => Err(Unproduced::refused(reason)),
            None => Err(Unproduced::refused("no producer for this row aspect")),
        }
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
        let mut rows = LogicalRows::default();
        let mut shown = |key: &RowKey, cell: &Cell| {
            if range.contains(key) {
                each(key, cell);
            }
        };
        let count = self
            .reads
            .scan(self.source, &start..=range.end(), |key, row| {
                rows.push(key, row, &mut shown);
            })?;
        rows.flush(&mut shown);
        Ok(count)
    }

    /// A tracked read of the logical row at `key`, present or absent,
    /// consuming only that row of its tree entry.
    pub(crate) fn tracked(&mut self, key: &RowKey) -> Result<Option<Arc<[Value]>>, Unproduced> {
        let row = self.reads.row(self.source, key)?;
        Ok(row.and_then(|row| row.cell_of(key.aspect()).map(Arc::clone)))
    }

    /// Calls `each` with every entity of `cluster` holding `aspect`, in
    /// entity order, and answers how many there were. The scan records one
    /// dependency on the whole cluster, however many rows it holds: a write
    /// inside the cluster re-evaluates the producer, a write outside it
    /// never does, and checking it costs one O(log N) range summary. Of
    /// the outputs produced in the cluster it reads only those of `aspect`,
    /// so a producer may sum the cluster its own output sits in. Only the
    /// subject's own cluster is scanned, and only when the subject belongs
    /// to a co-disclosure class: every row there is its owner's.
    pub fn scan_cluster(
        &mut self,
        cluster: u64,
        aspect: SchemaAspectId,
        mut each: impl FnMut(EntityId, &[Value]),
    ) -> Result<u64, Unproduced> {
        self.scan_cluster_rows(cluster, aspect, &mut each)
    }

    fn scan_cluster_rows(
        &mut self,
        cluster: u64,
        aspect: SchemaAspectId,
        each: &mut dyn FnMut(EntityId, &[Value]),
    ) -> Result<u64, Unproduced> {
        if cluster >= RESERVED_CLUSTERS {
            return Err(Unproduced::refused(
                "relational's own clusters are not scanned",
            ));
        }
        self.admit_fields(aspect)?;
        if !self.admit_cluster(cluster)? {
            return Ok(0);
        }
        if self.position.is_some()
            && (self.schema.derived().iter().any(|d| d.output() == aspect)
                || self
                    .schema
                    .aspect(aspect)
                    .is_ok_and(|a| a.table() == self.subject.table()))
        {
            self.forward_read = true;
            return Err(Unproduced::refused("use earlier to scan ranked subjects"));
        }
        let range = RowKey::cluster_range(Scope::Branch, cluster);
        let part = RowKey::new(Scope::Branch, cluster, NO_ITEM, aspect);
        let mut matched = 0;
        let mut rows = LogicalRows::default();
        let mut shown = |key: &RowKey, cell: &Cell| {
            if key.item() == NO_ITEM && key.aspect() == aspect {
                matched += 1;
                each(key.entity(), cell);
            }
        };
        self.reads.scan_part(
            self.source,
            range.start()..=range.end(),
            &part,
            |key, row| {
                rows.push(key, row, &mut shown);
            },
        )?;
        rows.flush(&mut shown);
        Ok(matched)
    }
}

/// The logical rows of a scan in key order. A produced aspect of an entity
/// follows the entity's bundle in the scan and stands in place of the
/// bundle's own row of that aspect, so the bundle is held back until every
/// aspect produced for its entity has been seen.
#[derive(Default)]
struct LogicalRows {
    held: Option<(RowKey, Arc<EntityBundle>)>,
    produced: Vec<(SchemaAspectId, Cell)>,
}

impl LogicalRows {
    fn push(&mut self, key: &RowKey, row: &RowVersion, each: &mut dyn FnMut(&RowKey, &Cell)) {
        match row {
            RowVersion::Cell { cell, .. }
                if key.bundled()
                    && self
                        .held
                        .as_ref()
                        .is_some_and(|(entry, _)| *entry == key.physical()) =>
            {
                self.produced.push((key.aspect(), Arc::clone(cell)));
            }
            RowVersion::Cell { cell, .. } => {
                self.flush(each);
                each(key, cell);
            }
            RowVersion::Bundle(bundle) => {
                self.flush(each);
                self.held = Some((*key, Arc::clone(bundle)));
            }
        }
    }

    /// Shows the held bundle's aspects, each produced one in its place.
    fn flush(&mut self, each: &mut dyn FnMut(&RowKey, &Cell)) {
        let Some((entry, bundle)) = self.held.take() else {
            return;
        };
        let mut produced = std::mem::take(&mut self.produced).into_iter().peekable();
        for (aspect, atom) in bundle.atoms() {
            while let Some((made, cell)) = produced.next_if(|(made, _)| *made < aspect) {
                each(&aspect_of(&entry, made), &cell);
            }
            match produced.next_if(|(made, _)| *made == aspect) {
                Some((_, cell)) => each(&aspect_of(&entry, aspect), &cell),
                None => each(&aspect_of(&entry, aspect), atom.cell()),
            }
        }
        for (made, cell) in produced {
            each(&aspect_of(&entry, made), &cell);
        }
    }
}
