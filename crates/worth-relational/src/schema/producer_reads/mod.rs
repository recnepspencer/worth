//! Tracked producer reads over the graph source and accepted index roots.
//! Read admission and order are enforced before returning any candidates.

mod disclosure;
mod disputes;
mod emission;
mod emitted;
mod fold;
pub use fold::{FoldLine, FoldNode};
mod frozen;
pub use emission::EmittedEndpoint;
pub(crate) use emission::{Local, Occurrence, PlannedName};
pub(crate) use emitted::{Children, Emissions, EmittedRows, Fields};
mod linked;
mod logical;
mod pair;
mod parent;
pub(crate) use parent::{Holder, Incoming, Opened, Parent, Parents, Standing, Terminal};
mod path;
mod rank;
mod reach;
mod stored;
pub(crate) use stored::StoredDerivedOutput;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_signal::{Pending, Reads, SourceId, SourceLayout};
use worth_value::Value;

use worth_ptree::CountAndMaxStamp;

use self::logical::LogicalRows;
use super::{DerivedDecl, Schema};
use crate::pages::{PagedTreeStore, Pages};
use crate::rows::{
    aspect_key, DirectoryRow, RowKey, RowVersion, Scope, StoredCell, NO_ITEM, RESERVED_CLUSTERS,
};

/// The paged row tree a producer reads.
pub(crate) type RowStore = PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>;
/// A producer's answer: its output, or why it refused its inputs.
pub(crate) type Produced = Result<(StoredDerivedOutput, Emissions), ProducerFailure>;

/// The whole observation shared by scalar readers and their cutoff.
pub(crate) fn scalar(value: &Produced) -> Result<&StoredDerivedOutput, &ProducerFailure> {
    value.as_ref().map(|(output, _)| output)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ProducerFailure {
    /// The request was stopped or passed its budget while the producer ran.
    /// The graph refuses the evaluation with the same stop, so no node ever
    /// holds this and nothing stores it.
    Stopped(worth_exec::Error),
    ReachIncomplete(&'static str, crate::TraversalLimit),
    Undisclosed,
    Order(&'static str),
    Refused(String),
    /// An unreadable input. Keep the failure on its output until disclosure.
    Store(Arc<worth_store::Error>),
}

pub(crate) enum ProbeRows<'a> {
    All(&'a mut Vec<EntityId>, Option<EntityId>),
    First(&'a mut Option<EntityId>),
}

type Reduce<'a> = dyn Fn(usize, EntityId, &[u8]) -> Result<Vec<u8>, crate::Error> + 'a;
type Probe<'a> = dyn FnMut(
        Option<EntityId>,
        SchemaAspectId,
        super::IndexQuery,
        u64,
        ProbeRows<'_>,
    ) -> Result<crate::regions::RowRegion, crate::Error>
    + 'a;
type GraphReads<'g> = Reads<'g, RowKey, Produced, RowVersion, RowStore, crate::regions::RowRegions>;

/// Propagate waits with `?`. An explicit refusal rejects the commit.
#[derive(Debug)]
pub struct Unproduced(Fault);

#[derive(Debug)]
enum Fault {
    Stopped(worth_exec::Error),
    Pending(Pending),
    Refused(String),
}

impl Unproduced {
    /// The producer declines the inputs it read, for `reason`.
    pub fn refused(reason: impl Into<String>) -> Self {
        Self(Fault::Refused(reason.into()))
    }

    /// The graph resolves pending reads and records refusals as outputs.
    pub(crate) fn into_output(self) -> Result<Produced, Pending> {
        match self.0 {
            Fault::Stopped(stop) => Ok(Err(ProducerFailure::Stopped(stop))),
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

/// Tracked reads stay in the subject's disclosure class. Linked reads
/// require a declared public projection before probing the adjacency.
pub struct DerivedReads<'r, 'g> {
    reads: &'r mut GraphReads<'g>,
    pages: &'r Pages,
    parent: Option<&'r Parent<'r>>,
    image: parent::Image,
    source: SourceId,
    subject: EntityId,
    output: SchemaAspectId,
    schema: &'r Schema,
    discloser_of_subject: Option<Option<EntityId>>,
    // A subject-only placement lookup needs no map allocation.
    subject_placement: Option<Option<DirectoryRow>>,
    remote_placements: BTreeMap<EntityId, Option<DirectoryRow>>,
    position: Option<rank::Position>,
    reduce: Option<&'r Reduce<'r>>,
    probe: Option<&'r mut Probe<'r>>,
    emitted: emission::Building,
    emission_failed: bool,
    /// The first stop or storage fault survives even a callback that catches it.
    failure: Option<ProducerFailure>,
    /// Evaluates the root of keyed children, which alone own its rows.
    children_own_rows: bool,
    /// A refusal the callback cannot catch: the output refuses with it.
    undisclosed: bool,
    standing: Option<&'static str>,
    pending: Option<Pending>,
    deferred: &'r dyn Fn(RowKey) -> Option<worth_store::Error>,
}

impl<'r, 'g> DerivedReads<'r, 'g> {
    pub(crate) fn new(
        (reads, pages): (&'r mut GraphReads<'g>, &'r Pages),
        source: SourceId,
        parent: Option<&'r Parent>,
        (subject, output): (EntityId, SchemaAspectId),
        schema: &'r Schema,
        deferred: &'r dyn Fn(RowKey) -> Option<worth_store::Error>,
    ) -> Self {
        Self {
            reads,
            pages,
            parent,
            image: Default::default(),
            source,
            subject,
            output,
            schema,
            discloser_of_subject: None,
            subject_placement: None,
            remote_placements: BTreeMap::new(),
            position: None,
            probe: None,
            reduce: None,
            emitted: emission::Building::default(),
            emission_failed: false,
            failure: None,
            children_own_rows: false,
            undisclosed: false,
            standing: None,
            pending: None,
            deferred,
        }
    }

    pub(crate) fn with_probe(mut self, reduce: &'r Reduce<'r>, probe: &'r mut Probe<'r>) -> Self {
        self.reduce = Some(reduce);
        self.probe = Some(probe);
        self
    }

    /// An incomplete read cannot justify any output, even if the callback
    /// catches the error. Return the wait to the graph before accepting it.
    pub(crate) fn evaluate(
        mut self,
        decl: &DerivedDecl,
        child: Option<(&[u8], &[u8])>,
    ) -> Result<Produced, Pending> {
        self.children_own_rows = child.is_none() && decl.has_children();
        let result = self.produce(decl, child);
        if let Some(failure) = self.failure {
            return Ok(Err(failure));
        }
        if self.undisclosed {
            return Ok(Err(ProducerFailure::Undisclosed));
        }
        if let Some(wait) = self.pending {
            return Err(wait);
        }
        if let Some(reason) = self.standing {
            return Ok(Err(ProducerFailure::Order(reason)));
        }
        if self.emission_failed && result.is_ok() {
            return Ok(Err(ProducerFailure::Refused(
                "invalid emitted row set".into(),
            )));
        }
        match result.map(StoredDerivedOutput::classify) {
            Ok(Ok(output)) => Ok(Ok((output, self.emitted.freeze()))),
            Ok(Err(_)) => Ok(Err(ProducerFailure::Refused(
                "a produced field exceeds the stored budget".into(),
            ))),
            Err(error) => error.into_output(),
        }
    }

    fn record<T>(&mut self, read: Result<T, Pending>) -> Result<T, Unproduced> {
        read.map_err(|wait| {
            self.pending.get_or_insert(wait);
            wait.into()
        })
    }

    /// Charges `units` of work to the commit or preview settling this
    /// output. A refusal ends that settlement with the stop, whatever the
    /// producer answers. Zero units only ask whether it was stopped.
    pub fn charge(&mut self, units: u64) -> Result<(), Unproduced> {
        // A later debit must not latch a graph-wide stop ahead of a failed input.
        if matches!(self.failure, Some(ProducerFailure::Store(_))) {
            return Err(Unproduced::refused("a producer input could not be loaded"));
        }
        let charged = self.reads.charge(units);
        charged.map_err(|stop| self.stop(stop))
    }

    fn stop(&mut self, stop: worth_exec::Error) -> Unproduced {
        self.failure.get_or_insert(ProducerFailure::Stopped(stop));
        Unproduced(Fault::Stopped(stop))
    }

    /// Whether `entity` exists on the branch.
    pub fn exists(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        Ok(self.read_placement(entity, None)?.is_some())
    }

    /// One disclosed aspect. Absence is tracked too.
    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Arc<[Value]>>, Unproduced> {
        self.admit_fields(aspect)?;
        let derived = self.position.is_some() && self.schema.produces(aspect);
        let Some(placement) = self.read_placement(entity, derived.then_some(aspect))? else {
            return Ok(None);
        };
        let cell = self.tracked(&aspect_key(placement, entity, aspect))?;
        cell.map(|cell| self.values(&cell)).transpose()
    }

    /// Read the producing node, including unsealed spills. A withheld
    /// row reads as absent, a missing producer on a live row refuses.
    pub fn produced(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Arc<[Value]>>, Unproduced> {
        self.admit_fields(aspect)?;
        let unproduced = || Unproduced::refused("no producer for this row aspect");
        if !self.schema.produces(aspect) {
            return Err(unproduced());
        }
        let Some(place) = self.read_placement(entity, Some(aspect))? else {
            return Ok(None);
        };
        self.produced_at(aspect_key(place, entity, aspect))
    }

    fn produced_at(&mut self, key: RowKey) -> Result<Option<Arc<[Value]>>, Unproduced> {
        let unproduced = || Unproduced::refused("no producer for this row aspect");
        let read = self.reads.producer_value(self.source, &key);
        match self.record(read)?.map(scalar) {
            Some(Ok(StoredDerivedOutput::Absent)) => Ok(None),
            Some(Ok(StoredDerivedOutput::Inline(fields))) => self.values(fields).map(Some),
            Some(Err(ProducerFailure::ReachIncomplete(name, limit))) => {
                Err(self.incomplete(name, *limit))
            }
            Some(Err(ProducerFailure::Stopped(stop))) => Err(self.stop(*stop)),
            Some(Err(ProducerFailure::Order(reason))) => Err(self.refuse_standing(reason)),
            Some(Err(ProducerFailure::Undisclosed)) => Err(self.undisclosed_link()),
            Some(Err(ProducerFailure::Refused(reason))) => Err(Unproduced::refused(reason)),
            Some(Err(ProducerFailure::Store(fault))) => Err(self.unavailable((**fault).clone())),
            // A live producer always takes precedence over the reopen
            // snapshot. Only a disclosed, still undeclared target can fail here.
            None => match (self.deferred)(key) {
                Some(fault) => Err(self.unavailable(fault)),
                None => Err(unproduced()),
            },
        }
    }

    fn unavailable(&mut self, fault: worth_store::Error) -> Unproduced {
        self.failure
            .get_or_insert_with(|| ProducerFailure::Store(Arc::new(fault)));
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

    /// Track count and newest stamp across the range, even when empty.
    pub(crate) fn scan_keys(
        &mut self,
        range: &RangeInclusive<RowKey>,
        mut each: impl FnMut(&RowKey, &StoredCell),
    ) -> Result<u64, Unproduced> {
        let start = range.start().physical();
        let mut rows = LogicalRows::default();
        let mut shown = |key: &RowKey, cell: &StoredCell| {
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
    pub(crate) fn tracked(&mut self, key: &RowKey) -> Result<Option<StoredCell>, Unproduced> {
        let read = self.reads.row(self.source, key);
        let row = self.record(read)?;
        Ok(row.and_then(|row| row.cell_of(key.aspect()).cloned()))
    }

    /// Visit this class cluster's matching rows in entity order. One range
    /// summary tracks the cluster and only the requested aspect's outputs.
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
        self.check_scan_order(aspect)?;
        if !self.admit_cluster(cluster)? {
            return Ok(0);
        }
        let range = RowKey::cluster_range(Scope::Branch, cluster);
        let part = RowKey::new(Scope::Branch, cluster, NO_ITEM, aspect);
        let (mut matched, mut unread, pages) = (0, None, self.pages);
        let mut rows = LogicalRows::default();
        let mut shown = |key: &RowKey, cell: &StoredCell| {
            if key.item() == NO_ITEM && key.aspect() == aspect {
                matched += 1;
                match cell.materialize(pages) {
                    Ok(fields) => each(key.entity(), &fields),
                    Err(error) => unread = unread.take().or(Some(error)),
                }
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
        match unread {
            Some(error) => Err(self.unread(error)),
            None => Ok(matched),
        }
    }
}

impl DerivedReads<'_, '_> {
    /// The tracked address and ordered member range of this invocation.
    pub fn group_subject(&mut self) -> Result<(EntityId, Vec<Value>, Vec<EntityId>), Unproduced> {
        let subject = self.subject;
        let bad = || Unproduced::refused("missing managed group");
        let (_, group) = self
            .schema
            .groups()
            .find(|(_, g)| g.table() == subject.table())
            .ok_or_else(bad)?;
        let owner = self.subject_discloser()?.ok_or_else(bad)?;
        let key = self.get(subject, group.key)?.ok_or_else(bad)?;
        let mut members = Vec::new();
        self.scan_keys(&group.members(subject).items_range(), |at, _| {
            members.push(at.item())
        })?;
        if members.is_empty() {
            return Err(bad());
        }
        Ok((owner, key.to_vec(), members))
    }
}

impl DerivedReads<'_, '_> {
    /// Observe the whole address, including a miss. Only the complete
    /// prefix installed by a settled predecessor can answer a reduction.
    pub fn reduced<S: worth_value::WorthSummary>(
        &mut self,
        aspect: SchemaAspectId,
        owner: EntityId,
        key: &[Value],
    ) -> Result<S, Unproduced> {
        use crate::regions::{Extent, Lane, RowRegion};
        let schema = self.schema;
        let bad = || Unproduced::refused("invalid reduction read");
        let plan = schema.reduction(aspect).map_err(|_| bad())?;
        if plan.fingerprint != S::FINGERPRINT.wire_tag()
            || plan.keys != key.len()
            || self.subject_scope()? != owner
            || !schema.completed_before(aspect, self.output)
        {
            return Err(self.out_of_order());
        }
        for &source in &plan.sources {
            self.admit_fields(source)?;
        }
        let slot = schema.group_slot(aspect).map_err(|_| bad())?;
        let key = super::key_bytes(key).map_err(|_| bad())?;
        let region = RowRegion::whole(Lane::Global(aspect), Extent::Reduction(owner, key.clone()));
        let read = self.reads.region(self.source, region);
        self.record(read)?;
        let bytes = self.reduce.ok_or_else(bad)?(slot, owner, &key)
            .map_err(|_| self.refuse_standing("unavailable reduction"))?;
        worth_value::decode_admitted(&bytes, worth_value::DecodeBudget::STORED).map_err(|_| bad())
    }
}
