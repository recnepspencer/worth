//! A footprint: the tables whose rows a consumer reads and the aspects of
//! them it reads. A live subscription narrowed to one is told only of
//! changes to them, and a view diff bounded by one reads and counts nothing
//! else.

use std::collections::BTreeSet;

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
    tables: BTreeSet<TableId>,
    aspects: BTreeSet<(TableId, SchemaAspectId)>,
    selector: Option<super::Selector>,
}

impl WatchFootprint {
    /// Watches nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also watches the rows of `table` themselves: their birth and
    /// removal, though it read none of their fields.
    pub fn table(mut self, table: TableId) -> Self {
        self.tables.insert(table);
        self
    }

    /// Also watches `aspect` of the rows of `table`, and those rows.
    pub fn with(mut self, table: TableId, aspect: SchemaAspectId) -> Self {
        self.aspects.insert((table, aspect));
        self.table(table)
    }

    /// Narrow scheduling only. The release fence and view diff still judge all watched fields.
    pub fn select(mut self, selector: super::Selector) -> Self {
        self.selector = Some(selector);
        self
    }

    pub fn selector(&self) -> Option<(TableId, &super::Selector)> {
        let &table = self.tables.first()?;
        (self.tables.len() == 1).then_some((table, self.selector.as_ref()?))
    }

    pub fn watches_table(&self, table: TableId) -> bool {
        self.tables.contains(&table)
    }

    /// Whether this footprint watches the given field of the table.
    pub fn watches(&self, table: TableId, aspect: SchemaAspectId) -> bool {
        self.aspects.contains(&(table, aspect))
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
        (low.bundled() || low.cluster() == directory)
            && self
                .tables
                .range(low.entity().table()..=high.entity().table())
                .next()
                .is_some()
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
        let witnessed = self.tables.iter().any(|&table| to.schema.witnessed(table));
        if same && !witnessed {
            let entered = old.tree().diff_intersecting(
                new.tree(),
                |a, b| self.intersects(a, b),
                |key, _, _| {
                    entities.insert(key.entity());
                },
            )?;
            to.note_entered(entered);
        } else if same || super::diff_scope::incremental_eligible(to, from)? {
            // Follow moves through the reverse witness records and policy
            // paths before narrowing the resulting logical aspect keys.
            return to.differing(from, |key| self.covers(key));
        } else {
            // A different authority can re-decide every watched row.
            for &table in &self.tables {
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
