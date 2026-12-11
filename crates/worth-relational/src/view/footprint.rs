//! A footprint: the tables whose rows a consumer reads and the aspects of
//! them it reads. A live subscription narrowed to one is told only of
//! changes to them, and a view diff bounded by one reads and counts nothing
//! else.

use std::collections::BTreeSet;

use worth_id::{SchemaAspectId, TableId};

use crate::rows::{RowKey, PRESENCE, RESERVED_CLUSTERS};

/// The tables whose rows a consumer reads, and the aspects of them it
/// reads; changes to any other aspect of a program row never concern it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WatchFootprint {
    /// Tables whose rows' birth and removal concern it, whatever fields
    /// (none, for a row of no fields) it reads of them.
    tables: BTreeSet<TableId>,
    aspects: BTreeSet<(TableId, SchemaAspectId)>,
    equality: Option<(SchemaAspectId, i64)>,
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

    /// Routes live wakes by equality on a watched open, ordered, single-Int
    /// aspect of the sole table. Unsupported shapes keep ordinary footprint
    /// delivery. This hint never restricts a view diff or grants disclosure.
    pub fn with_int_equality(mut self, aspect: SchemaAspectId, key: i64) -> Self {
        self.equality = Some((aspect, key));
        self
    }

    pub(crate) fn equality(&self) -> Option<(TableId, SchemaAspectId, i64)> {
        let (aspect, key) = self.equality?;
        let &table = self.tables.first()?;
        (self.tables.len() == 1 && self.watches(table, aspect)).then_some((table, aspect, key))
    }

    pub(crate) fn watches_table(&self, table: TableId) -> bool {
        self.tables.contains(&table)
    }

    /// Whether this footprint watches the given field of the table.
    pub fn watches(&self, table: TableId, aspect: SchemaAspectId) -> bool {
        self.aspects.contains(&(table, aspect))
    }

    /// Whether a change to row `key` may tell the consumer a row it reads:
    /// a watched aspect of a program row, or the presence of a row of a
    /// table it watches, which a row's birth or removal changes.
    pub(crate) fn covers(&self, key: &RowKey) -> bool {
        let (table, aspect) = (key.entity().table(), key.aspect());
        key.cluster() < RESERVED_CLUSTERS
            && match aspect == PRESENCE {
                true => self.watches_table(table),
                false => self.watches(table, aspect),
            }
    }
}
