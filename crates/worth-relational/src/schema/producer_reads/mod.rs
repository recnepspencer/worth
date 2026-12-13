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
//! A derived output is a key its producer produces: reading it, by point
//! or by scan, reads the producer's settled output, never the row an
//! earlier settlement left, so a chain of outputs settles in one pass.

mod disclosure;
mod emission;
pub use emission::EmittedEndpoint;
pub(crate) use emission::{Emissions, Local, PlannedName};
mod logical;
mod rank;

use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_signal::{Pending, Reads, SourceId, SourceLayout};
use worth_value::Value;

use worth_ptree::CountAndMaxStamp;

use self::logical::LogicalRows;
use super::{DerivedDecl, DerivedOutput, Schema};
use crate::pages::PagedTreeStore;
use crate::rows::{
    aspect_key, directory_key, Cell, DirectoryRow, RowKey, RowVersion, Scope, NO_ITEM,
    RESERVED_CLUSTERS,
};

/// The paged row tree a producer reads.
pub(crate) type RowStore = PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>;
/// A producer's answer: its output, or why it refused its inputs.
pub(crate) type Produced = Result<(DerivedOutput, Emissions), ProducerFailure>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ProducerFailure {
    Refused(String),
    Store(Arc<worth_store::Error>),
}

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
            Fault::Refused(reason) => Ok(Err(ProducerFailure::Refused(reason))),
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
    emitted: Emissions,
    emission_failed: bool,
    forward_read: bool,
    pending: Option<Pending>,
    deferred: &'r dyn Fn(RowKey) -> Option<worth_store::Error>,
    fault: Option<Arc<worth_store::Error>>,
}

impl<'r, 'g> DerivedReads<'r, 'g> {
    pub(crate) fn new(
        reads: &'r mut GraphReads<'g>,
        source: SourceId,
        (subject, output): (EntityId, SchemaAspectId),
        schema: &'r Schema,
        deferred: &'r dyn Fn(RowKey) -> Option<worth_store::Error>,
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
            emitted: Emissions::default(),
            emission_failed: false,
            forward_read: false,
            pending: None,
            deferred,
            fault: None,
        }
    }

    /// An incomplete read cannot justify any output, even if the callback
    /// catches the error. Return the wait to the graph before accepting it.
    pub(crate) fn evaluate(mut self, decl: &DerivedDecl) -> Result<Produced, Pending> {
        let result = self.run(decl);
        if let Some(wait) = self.pending {
            return Err(wait);
        }
        if let Some(fault) = self.fault {
            return Ok(Err(ProducerFailure::Store(fault)));
        }
        if self.emission_failed && result.is_ok() {
            return Ok(Err(ProducerFailure::Refused(
                "invalid emitted row set".into(),
            )));
        }
        match result {
            Ok(output) => Ok(Ok((output, self.emitted))),
            Err(error) => error.into_output(),
        }
    }

    fn record<T>(&mut self, read: Result<T, Pending>) -> Result<T, Unproduced> {
        read.map_err(|wait| {
            self.pending.get_or_insert(wait);
            wait.into()
        })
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
        if !self.disclosed_with_subject(entity)? {
            return Ok(false);
        }
        let Some(place) = self.placement(entity)? else {
            return Ok(false);
        };
        self.check_order(entity, place, None)?;
        Ok(true)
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
        let read = self.reads.producer_value(self.source, &key);
        match self.record(read)? {
            Some(Ok((DerivedOutput::Absent, _))) => Ok(None),
            Some(Ok((output, _))) => Ok(Some(output)),
            Some(Err(ProducerFailure::Refused(reason))) => Err(Unproduced::refused(reason)),
            Some(Err(ProducerFailure::Store(fault))) => Err(self.unavailable(Arc::clone(fault))),
            // A live producer always takes precedence over the reopen
            // snapshot. Only a disclosed, still undeclared target can fail here.
            None => match (self.deferred)(key) {
                Some(fault) => Err(self.unavailable(Arc::new(fault))),
                None => Err(Unproduced::refused("no producer for this row aspect")),
            },
        }
    }

    fn unavailable(&mut self, fault: Arc<worth_store::Error>) -> Unproduced {
        self.fault.get_or_insert(fault);
        Unproduced::refused("a producer input could not be loaded")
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
            });
        let count = self.record(count)?;
        rows.flush(&mut shown);
        Ok(count)
    }

    /// A tracked read of the logical row at `key`, present or absent,
    /// consuming only that row of its tree entry.
    pub(crate) fn tracked(&mut self, key: &RowKey) -> Result<Option<Arc<[Value]>>, Unproduced> {
        let read = self.reads.row(self.source, key);
        let row = self.record(read)?;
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
        let read = self.reads.scan_part(
            self.source,
            range.start()..=range.end(),
            &part,
            |key, row| {
                rows.push(key, row, &mut shown);
            },
        );
        self.record(read)?;
        rows.flush(&mut shown);
        Ok(matched)
    }
}
