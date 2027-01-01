//! An entity's declared fields as the audience observes them. Every
//! declared field is its own single-field aspect, and all of an entity's
//! aspects share one bundle, so a read of any subset of its fields is one
//! placement lookup and one bundle lookup; only the requested aspects are
//! disclosed, and only those the audience observes are ever read.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use worth_authz::{DisclosedOptional, DisclosedRow, Disclosure, FieldAccess, RowRef, RowShape};
use worth_exec::{ChargedBytes, Work};
use worth_id::{usize_to_u64, EntityId, SchemaAspectId, Stamp, TableId};
use worth_value::{Timestamp, Value};

use super::lookup::DisclosedLookup;
use super::ReadView;
use crate::pages::Pages;
use crate::rows::{
    directory_range, DirectoryRow, EntityBundle, RowCursor, RowKey, Scope, StoredCell, PRESENCE,
};
use crate::Error;

/// An entity's requested field cells as one audience observes them, with
/// the row they are disclosed on: one verdict per requested aspect, in
/// request order.
pub type DisclosedFields = (RowRef, Vec<DisclosedOptional<Arc<[Value]>>>);

/// Shared only by the reads of one offer, including parallel and nested demands.
pub(super) struct Deadlines {
    pub(super) sample: Option<Timestamp>,
    bounds: Mutex<TimeBounds>,
}

#[derive(Default)]
struct TimeBounds {
    valid_until: Option<i64>,
    wake: Option<i64>,
}

/// A disclosed selection to resample at the current commit. Outputs can
/// change which addresses they read without changing their scalar.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub enum MemoDeadline {
    Row(EntityId),
    Output(EntityId, SchemaAspectId),
    Group(EntityId, SchemaAspectId, Vec<u8>),
}

impl MemoDeadline {
    pub fn units(&self) -> usize {
        match self {
            Self::Row(_) | Self::Output(..) => 1,
            Self::Group(_, _, key) => 1 + key.len().div_ceil(64),
        }
    }
}

/// Per producer, independent of the offer shared by the whole demand tree.
/// One extra identity marks overflow and makes the answer ineligible for reuse.
pub(super) struct DeadlineSources {
    limit: usize,
    held: Mutex<RecordedDeadlines>,
}

#[derive(Default)]
struct RecordedDeadlines {
    units: usize,
    sources: BTreeSet<MemoDeadline>,
}

impl ReadView {
    /// Start a separate reduction at the same pinned root.
    pub fn for_display(&self, sample: Timestamp) -> Self {
        self.with_deadlines(Some(sample))
    }

    // Evidence also keeps deadlines that have already passed.
    pub fn with_deadlines(&self, sample: Option<Timestamp>) -> Self {
        let mut view = self.share();
        view.deadlines = (!self.schema.deadlines().is_empty()).then(|| {
            Arc::new(Deadlines {
                sample,
                bounds: Mutex::default(),
            })
        });
        view
    }

    /// A disclosure refresh of the same pin remains part of the original offer.
    pub fn inherit_deadlines(&mut self, prior: &Self) {
        self.deadlines.clone_from(&prior.deadlines);
    }

    /// Give a producer its own bounded record of visible deadline-bearing rows,
    /// including rows whose optional deadline is absent at this commit.
    pub fn for_producer(self: &Arc<Self>, limit: usize) -> Arc<Self> {
        if self.schema.deadlines().is_empty() {
            return self.for_answer();
        }
        Arc::new(Self {
            deadline_sources: Some(Arc::new(DeadlineSources {
                limit,
                held: Mutex::default(),
            })),
            ..self.separate_answer()
        })
    }

    /// Finish a confined producer after its last parallel read has joined.
    pub fn take_deadline_sources(&self) -> Result<BTreeSet<MemoDeadline>, Error> {
        match &self.deadline_sources {
            Some(record) => {
                Ok(std::mem::take(&mut *record.held.lock().map_err(|_| Error::Poisoned)?).sources)
            }
            None => Ok(BTreeSet::new()),
        }
    }

    pub(super) fn tracks_deadlines(&self) -> bool {
        self.deadlines.is_some() || self.deadline_sources.is_some()
    }

    /// Candidate and validation reads share disclosure, but only the final
    /// selection contributes to a display or to reusable producer evidence.
    pub fn for_candidates(&self) -> Option<Self> {
        self.tracks_deadlines().then(|| Self {
            deadlines: None,
            deadline_sources: None,
            ..self.share()
        })
    }

    pub fn next_deadline(&self) -> Result<Option<Timestamp>, Error> {
        let Some(d) = &self.deadlines else {
            return Ok(None);
        };
        Ok(d.bounds
            .lock()
            .map_err(|_| Error::Poisoned)?
            .wake
            .map(Timestamp::from_unix_micros))
    }

    /// Unlike a wake, an already elapsed validity bound still matters.
    pub fn valid_until(&self) -> Result<Option<Timestamp>, Error> {
        let Some(d) = &self.deadlines else {
            return Ok(None);
        };
        Ok(d.bounds
            .lock()
            .map_err(|_| Error::Poisoned)?
            .valid_until
            .map(Timestamp::from_unix_micros))
    }

    /// A disclosed answer carries the earliest bound of its recorded inputs.
    pub fn observe_deadline(&self, end: Timestamp) -> Result<(), Error> {
        if let Some(d) = &self.deadlines {
            let mut bounds = d.bounds.lock().map_err(|_| Error::Poisoned)?;
            bounds.valid_until =
                crate::kernel::deadline_meet(bounds.valid_until, end.unix_micros(), None);
            bounds.wake = crate::kernel::deadline_meet(
                bounds.wake,
                end.unix_micros(),
                d.sample.map(Timestamp::unix_micros),
            );
        }
        Ok(())
    }

    /// A query can inspect many more rows than it returns. Bind only the
    /// rows in its final readout, under the same disclosure as the query.
    pub fn collect_selected(&self, rows: impl Iterator<Item = EntityId>) -> Result<(), Error> {
        if self.tracks_deadlines() {
            for entity in rows {
                if self.schema.deadlines().contains_key(&entity.table()) {
                    self.exists(entity)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn record_deadline(&self, source: MemoDeadline) -> Result<(), Error> {
        if let Some(record) = &self.deadline_sources {
            let mut held = record.held.lock().map_err(|_| Error::Poisoned)?;
            let units = source.units();
            if held.units <= record.limit && held.sources.insert(source) {
                held.units += units;
            }
        }
        Ok(())
    }

    /// Re-disclose every dependency under this view, including the current
    /// selected inputs of equal-valued outputs.
    pub fn collect_deadlines(&self, sources: &BTreeSet<MemoDeadline>) -> Result<(), Error> {
        if self.deadlines.is_none() {
            return Ok(());
        }
        for source in sources {
            match source {
                MemoDeadline::Row(row) => {
                    self.exists(*row)?;
                }
                MemoDeadline::Output(row, aspect) => {
                    if crate::kernel::follow_output(
                        self.tracks_reductions(),
                        crate::kernel::DeadlineSource::Memo,
                    ) {
                        self.get(*row, *aspect)?;
                    }
                }
                MemoDeadline::Group(owner, aspect, key) => {
                    self.group_deadline(*owner, *aspect, key)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn collect_deadline(
        &self,
        disclosure: &Disclosure<'_>,
        row: RowRef,
        bundle: Option<&EntityBundle>,
    ) -> Result<(), Error> {
        if !self.tracks_deadlines() {
            return Ok(());
        }
        let Some(&aspect) = self.schema.deadlines().get(&row.entity().table()) else {
            return Ok(());
        };
        self.record_deadline(MemoDeadline::Row(row.entity()))?;
        if self.deadlines.is_none() {
            return Ok(());
        }
        // Inspect only a fully disclosed deadline, even for a partial projection.
        let access = disclosure.row(row, &self.shape(aspect)?)?;
        if let DisclosedOptional::Present(cell) =
            access.optional(0, || bundle.and_then(|b| b.cell(aspect)))
            && let [Value::Timestamp(end)] = cell.fields()?
        {
            self.observe_deadline(*end)?;
        }
        Ok(())
    }

    /// The single-field aspects `aspects` of `entity` with the row they
    /// are disclosed on: each cell present (a cleared field reads as
    /// absent), absent or withheld; `None` when the entity is absent or
    /// hidden, never which. A withheld field's cell is never read.
    pub fn fields(
        &self,
        entity: EntityId,
        aspects: &[SchemaAspectId],
    ) -> Result<Option<DisclosedFields>, Error> {
        Ok(self.fields_many(&[entity], aspects)?.pop())
    }

    /// Visible rows once each in entity order, with cells in request order.
    /// Every row shares the selected access and, for history, its head fence.
    pub fn fields_many(
        &self,
        entities: &[EntityId],
        aspects: &[SchemaAspectId],
    ) -> Result<Vec<DisclosedFields>, Error> {
        if entities.len() == 1 {
            return self
                .disclose(|disclosure| self.fields_in(disclosure, entities, None, aspects, None));
        }
        self.batch_fields(entities.to_vec(), None, aspects, None)
    }

    /// Project a table or one cluster in a single disclosure pass.
    /// When metered, charge one unit and the supplied bytes per visible row.
    pub fn scan_fields(
        &self,
        table: TableId,
        cluster: Option<u64>,
        aspects: &[SchemaAspectId],
        charge: Option<(&Work, ChargedBytes)>,
    ) -> Result<Vec<DisclosedFields>, Error> {
        if cluster.is_some() {
            return self.batch_fields(
                self.table_candidates(table, cluster)?,
                cluster,
                aspects,
                charge,
            );
        }
        self.table_scans.fetch_add(1, Ordering::Relaxed);
        // The directory has exactly one placement per entity, in entity
        // order. Reuse it instead of descending the same tree per row.
        let mut placements = Vec::new();
        let mut failure = None;
        self.rows().scan(
            &directory_range(table),
            |key, atom| match DirectoryRow::decode(atom.cell()) {
                Ok(at) => placements.push((key.entity(), Some(at))),
                Err(error) => failure = Some(error),
            },
        )?;
        if let Some(error) = failure {
            return Err(error);
        }
        self.disclose(|disclosure| {
            self.project_fields(disclosure, placements.into_iter(), None, aspects, charge)
        })
    }

    fn batch_fields(
        &self,
        mut ids: Vec<EntityId>,
        cluster: Option<u64>,
        aspects: &[SchemaAspectId],
        charge: Option<(&Work, ChargedBytes)>,
    ) -> Result<Vec<DisclosedFields>, Error> {
        ids.sort_unstable();
        ids.dedup();
        self.disclose(|disclosure| self.fields_in(disclosure, &ids, cluster, aspects, charge))
    }

    /// Project distinct candidates in their supplied order under an existing disclosure.
    pub(super) fn fields_in(
        &self,
        disclosure: &Disclosure<'_>,
        ids: &[EntityId],
        cluster: Option<u64>,
        aspects: &[SchemaAspectId],
        charge: Option<(&Work, ChargedBytes)>,
    ) -> Result<Vec<DisclosedFields>, Error> {
        self.project_fields(
            disclosure,
            ids.iter().map(|&id| (id, None)),
            cluster,
            aspects,
            charge,
        )
    }

    fn project_fields(
        &self,
        disclosure: &Disclosure<'_>,
        candidates: impl ExactSizeIterator<Item = (EntityId, Option<DirectoryRow>)>,
        cluster: Option<u64>,
        aspects: &[SchemaAspectId],
        charge: Option<(&Work, ChargedBytes)>,
    ) -> Result<Vec<DisclosedFields>, Error> {
        let selection = self.selection(aspects)?;
        let count = candidates.len();
        let mut bundles = RowCursor::new(self.rows());
        let mut rows = Vec::new();
        for (entity, placement) in candidates {
            let located = match placement {
                Some(at) => Self::disclose_placement(entity, at, disclosure)?,
                None => self.locate_in(entity, disclosure)?,
            };
            let DisclosedLookup::Visible(at) = located else {
                continue;
            };
            if cluster.is_some_and(|id| at.cluster() != id) {
                continue;
            }
            // Refusal is observable. Only a visible candidate may
            // spend the caller's budget, before reading its fields.
            if let Some((work, bytes)) = charge {
                work.charge(1, bytes)?;
            }
            let bundle = bundles.bundle(at.key(PRESENCE))?;
            rows.push(selection.read(self, disclosure, at.row(), bundle.as_deref(), None)?);
        }
        self.note_projected(count, rows.len());
        self.note_fields(rows.len(), aspects.len());
        Ok(rows)
    }

    pub(super) fn selection(&self, aspects: &[SchemaAspectId]) -> Result<Selection<'_>, Error> {
        let fields = aspects
            .iter()
            .map(|&aspect| Ok((aspect, self.shape(aspect)?)))
            .collect::<Result<_, Error>>()?;
        Ok(Selection(fields, self))
    }

    pub(super) fn note_fields(&self, rows: usize, aspects: usize) {
        self.aspects_read.fetch_add(
            usize_to_u64(rows) * usize_to_u64(aspects),
            Ordering::Relaxed,
        );
    }

    /// How many aspects field reads on this view (and its clones) have
    /// disclosed: a read charges exactly the aspects it requested.
    pub fn aspects_read(&self) -> u64 {
        self.aspects_read.load(Ordering::Relaxed)
    }

    /// The newest stamp of the rows of `entity` the audience observes, for
    /// [`Tx::expect_stamp`](crate::Tx::expect_stamp); `None` when absent or
    /// hidden. An aspect with a field the audience may not observe (withheld,
    /// or a secret seen only as its summary) never moves it, so a write the
    /// reader cannot see leaves its stamp byte-identical.
    pub fn stamp(&self, entity: EntityId) -> Result<Option<Stamp>, Error> {
        self.disclose(|disclosure| {
            let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)? else {
                return Ok(None);
            };
            let Some(bundle) = self.rows().bundle(&at.key(PRESENCE))? else {
                return Ok(None);
            };
            self.collect_deadline(disclosure, at.row(), Some(&bundle))?;
            let mut newest = None;
            for (aspect, atom) in bundle.atoms() {
                if aspect == PRESENCE
                    || (self
                        .schema()
                        .pick_disclosed(self.rows(), disclosure, entity, aspect)?
                        && self
                            .schema
                            .aspect(aspect)?
                            .observed_by(disclosure, at.row())?)
                {
                    newest = newest.max(Some(atom.stamp()));
                }
            }
            Ok(newest)
        })
    }

    /// Every entity of `table` the audience may see, in entity order; in
    /// `cluster` alone when given, read as that cluster's one contiguous
    /// key range of bundles.
    pub fn entities(&self, table: TableId, cluster: Option<u64>) -> Result<Vec<EntityId>, Error> {
        let candidates = self.table_candidates(table, cluster)?;
        self.disclose(|disclosure| {
            let mut visible = Vec::with_capacity(candidates.len());
            for entity in candidates {
                if let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)?
                    && cluster.is_none_or(|cluster| at.cluster() == cluster)
                {
                    visible.push(entity);
                }
            }
            Ok(visible)
        })
    }

    pub(super) fn table_candidates(
        &self,
        table: TableId,
        cluster: Option<u64>,
    ) -> Result<Vec<EntityId>, Error> {
        self.table_scans.fetch_add(1, Ordering::Relaxed);
        Ok(match cluster {
            Some(cluster) => {
                let range = RowKey::tables_range(Scope::Branch, cluster, [table, table]);
                self.rows().entities_in(&range)?
            }
            None => {
                let mut found = Vec::new();
                self.rows()
                    .scan(&directory_range(table), |key, _| found.push(key.entity()))?;
                found
            }
        })
    }
}

/// The values a projection of `cell` reads: the row's verdict is taken
/// first, and a spilled field is loaded only where the audience observes
/// it. A withheld one stands as an empty field of its kind, which no
/// projection shows, so its blob is never read.
pub fn disclosable(
    disclosure: &Disclosure<'_>,
    pages: &Pages,
    (row, shape): (RowRef, &RowShape),
    cell: &StoredCell,
) -> Result<Arc<[Value]>, Error> {
    if cell.inline().is_some() {
        return cell.materialize(pages);
    }
    let access = disclosure.row(row, shape)?;
    let mut values = Vec::with_capacity(cell.len());
    for (at, slot) in cell.slots().enumerate() {
        // Every member of a one-field aspect shares its one verdict.
        let field = if shape.len() == 1 { 0 } else { at };
        values.push(match access.field_access(field) {
            FieldAccess::Withheld | FieldAccess::Sealed => slot.withheld()?,
            FieldAccess::Revealable | FieldAccess::Observed => slot.materialize(pages)?,
        });
    }
    Ok(values.into())
}

pub(super) struct Selection<'a>(Vec<(SchemaAspectId, RowShape)>, &'a ReadView);

/// A disclosed cell's values, each spilled field read from its blob.
fn loaded(
    pages: &Pages,
    cell: Option<StoredCell>,
) -> Result<DisclosedOptional<Arc<[Value]>>, Error> {
    Ok(match cell {
        Some(cell) => DisclosedOptional::Present(cell.materialize(pages)?),
        None => DisclosedOptional::Absent,
    })
}

impl Selection<'_> {
    /// A probe on a requested single-field aspect supplies its own verdict.
    pub(super) fn read(
        &self,
        view: &ReadView,
        disclosure: &Disclosure<'_>,
        row: RowRef,
        bundle: Option<&EntityBundle>,
        probed: Option<(SchemaAspectId, &DisclosedRow)>,
    ) -> Result<DisclosedFields, Error> {
        let pages = view.rows().pages();
        let mut fields = Vec::with_capacity(self.0.len());
        for &(aspect, ref shape) in &self.0 {
            if !view
                .schema()
                .pick_disclosed(view.rows(), disclosure, row.entity(), aspect)?
            {
                fields.push(DisclosedOptional::Withheld);
                continue;
            }
            let cell = || {
                bundle
                    .and_then(|b| b.cell(aspect))
                    .filter(|c| !c.is_empty())
                    .cloned()
            };
            if let Some((key, projected)) = probed
                && key == aspect
                && shape.len() == 1
            {
                // A one-field aspect has one policy for all its members.
                fields.push(if projected.observed() {
                    loaded(pages, cell())?
                } else {
                    DisclosedOptional::Withheld
                });
                continue;
            }
            let access = disclosure.row(row, shape)?;
            // A multi-column cell can be returned only as a whole.
            if (1..shape.len()).any(|i| {
                matches!(
                    access.field_access(i),
                    FieldAccess::Withheld | FieldAccess::Sealed
                )
            }) {
                fields.push(DisclosedOptional::Withheld);
            } else {
                // The verdict comes first: a withheld cell is never loaded.
                fields.push(match access.optional(0, cell) {
                    DisclosedOptional::Present(cell) => loaded(pages, Some(cell))?,
                    DisclosedOptional::Absent => DisclosedOptional::Absent,
                    DisclosedOptional::Withheld => DisclosedOptional::Withheld,
                });
            }
        }
        self.1.collect_deadline(disclosure, row, bundle)?;
        Ok((row, fields))
    }
}
