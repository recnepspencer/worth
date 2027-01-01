//! A footprint: the tables whose rows a consumer reads and the aspects of
//! them it reads. A live subscription narrowed to one is told only of
//! changes to them, and a view diff bounded by one reads and counts nothing
//! else.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use worth_id::{EntityId, SchemaAspectId, TableId};

use super::ReadView;
use crate::rows::{directory_range, RowKey, SystemCluster, PRESENCE, RESERVED_CLUSTERS};
use crate::Error;

/// The tables whose rows a consumer reads, and the aspects of them it
/// reads; changes to any other aspect of a program row never concern it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WatchFootprint {
    /// Tables whose rows' birth and removal concern it, whatever fields
    /// (none, for a row of no fields) it reads of them.
    tables: Box<[TableId]>,
    aspects: Box<[(TableId, SchemaAspectId)]>,
    /// Of a table named here, only changes to rows the selector meets.
    selectors: Box<[(TableId, super::Selector)]>,
    home_records: Box<[RowKey]>,
}

/// Adds `item` to an ascending set. A parked query holds its footprint for
/// as long as it lives, so the set keeps no spare room.
fn include<T: Ord>(set: &mut Box<[T]>, item: T) {
    if let Err(at) = set.binary_search(&item) {
        let mut held = std::mem::take(set).into_vec();
        held.insert(at, item);
        *set = held.into_boxed_slice();
    }
}

impl WatchFootprint {
    /// Watches nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also watches the rows of `table` themselves: their birth and
    /// removal, though it read none of their fields.
    pub fn table(mut self, table: TableId) -> Self {
        include(&mut self.tables, table);
        self
    }

    /// Also watches `aspect` of the rows of `table`, and those rows.
    pub fn with(mut self, table: TableId, aspect: SchemaAspectId) -> Self {
        include(&mut self.aspects, (table, aspect));
        self.table(table)
    }

    /// Narrows which rows of `table` schedule the consumer; its other
    /// tables still schedule it on any row. The release fence and view diff
    /// judge all watched fields either way.
    pub fn select(mut self, table: TableId, mut selector: super::Selector) -> Self {
        if let super::Selector::Keys { ranges, .. } = &mut selector {
            ranges.shrink_to_fit();
        }
        let mut held = self.selectors.into_vec();
        held.retain(|(other, _)| *other != table);
        held.push((table, selector));
        held.sort_unstable_by_key(|(other, _)| *other);
        self.selectors = held.into_boxed_slice();
        self
    }

    /// Also watches writes of the keyed home record stored at `record`
    /// ([`crate::keyed_record_key`]), which no branch row change carries.
    pub fn home_record(mut self, record: RowKey) -> Self {
        include(&mut self.home_records, record);
        self
    }

    pub(crate) fn aspects(&self) -> impl Iterator<Item = (TableId, SchemaAspectId)> + '_ {
        self.aspects.iter().copied()
    }

    pub fn tables(&self) -> impl Iterator<Item = TableId> + '_ {
        self.tables.iter().copied()
    }

    pub fn selector(&self, table: TableId) -> Option<&super::Selector> {
        let held = self.selectors.iter().find(|(held, _)| *held == table);
        held.map(|(_, selector)| selector)
    }

    pub fn home_records(&self) -> impl Iterator<Item = RowKey> + '_ {
        self.home_records.iter().copied()
    }

    pub fn watches_table(&self, table: TableId) -> bool {
        self.tables.binary_search(&table).is_ok()
    }

    /// Whether this footprint watches the given field of the table.
    pub fn watches(&self, table: TableId, aspect: SchemaAspectId) -> bool {
        self.aspects.binary_search(&(table, aspect)).is_ok()
    }

    /// Whether a change to row `key` may tell the consumer a row it reads:
    /// a watched aspect of a program row, or the presence of a row of a
    /// table it watches, which a row's birth or removal changes.
    pub fn covers(&self, key: &RowKey) -> bool {
        let (table, aspect) = (key.entity().table(), key.aspect());
        key.cluster() < RESERVED_CLUSTERS
            && match aspect == PRESENCE {
                true => self.watches_table(table),
                false => self.watches(table, aspect),
            }
    }
}

impl WatchFootprint {
    /// Within a cluster, entity keys sort by table. A subtree spanning
    /// clusters may contain any table. Directory changes also matter when
    /// two disclosure scopes map to the same physical cluster.
    fn intersects(&self, low: &RowKey, high: Option<&RowKey>) -> bool {
        let directory = SystemCluster::Directory.id();
        if low.cluster() > directory {
            return false;
        }
        let Some(high) = high else { return true };
        if low.cluster() != high.cluster() {
            return true;
        }
        let first = self
            .tables
            .partition_point(|&table| table < low.entity().table());
        (low.bundled() || low.cluster() == directory)
            && self
                .tables
                .get(first)
                .is_some_and(|&table| table <= high.entity().table())
    }

    pub(super) fn differing(
        &self,
        from: &ReadView,
        to: &ReadView,
    ) -> Result<BTreeSet<(EntityId, SchemaAspectId)>, Error> {
        let (old, new) = (from.rows(), to.rows());
        let mut entities = BTreeSet::new();
        let same = to.same_filter(from)?;
        // Only a watched witness-dependent row can change visibility when
        // an unrelated table's placements move under an unchanged filter.
        let witnessed = self.tables().any(|table| to.schema.witnessed(table));
        if same && !witnessed {
            let entered = old.tree().diff_intersecting(
                new.tree(),
                |a, b| self.intersects(a, b),
                |key, _, _| {
                    entities.insert(key.entity());
                    Ok(())
                },
            )?;
            to.note_entered(entered);
        } else if same || super::diff_scope::incremental_eligible(to, from)? {
            // Follow moves through the reverse witness records and policy
            // paths before narrowing the resulting logical aspect keys.
            return to.differing(from, |key| self.covers(key));
        } else {
            // A different authority can re-decide every watched row.
            for table in self.tables() {
                for rows in [old, new] {
                    rows.scan(&directory_range(table), |key, _| {
                        entities.insert(key.entity());
                    })?;
                }
            }
        }
        let mut keys = BTreeSet::new();
        super::diff_scope::entity_aspects(
            (old, new),
            &entities,
            |key| self.covers(key),
            &mut keys,
        )?;
        Ok(keys)
    }
}

impl ReadView {
    /// Compare a table projection and individual rows in one bounded diff.
    pub fn same_projection(
        &self,
        old: &ReadView,
        rows: &BTreeMap<EntityId, BTreeSet<SchemaAspectId>>,
        tables: &BTreeMap<TableId, BTreeSet<SchemaAspectId>>,
        page: NonZeroUsize,
    ) -> Result<bool, Error> {
        use std::ops::ControlFlow;
        let mut watch = WatchFootprint::new();
        for (table, selected) in tables
            .iter()
            .map(|(&t, s)| (t, s))
            .chain(rows.iter().map(|(r, s)| (r.table(), s)))
        {
            for &aspect in selected {
                watch = watch.with(table, aspect);
            }
        }
        let mut same = true;
        self.changed_aspect_pages(old, Some(&watch), page.get(), |page| {
            for row in page {
                if rows
                    .get(&row.entity)
                    .into_iter()
                    .chain(tables.get(&row.entity.table()))
                    .any(|fields| fields.contains(&row.aspect))
                {
                    same = false;
                    return Ok::<_, Error>(ControlFlow::Break(()));
                }
            }
            Ok(ControlFlow::Continue(()))
        })?;
        Ok(same)
    }
}
