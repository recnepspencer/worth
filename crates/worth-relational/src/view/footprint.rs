//! A footprint: the aspects of each table's rows a consumer reads. A live
//! subscription narrowed to one is told only of changes to them, and a
//! view diff bounded by one reads and counts nothing else.

use std::collections::BTreeSet;

use worth_id::{SchemaAspectId, TableId};

use crate::rows::{RowKey, PRESENCE, RESERVED_CLUSTERS};

/// The aspects of rows of each table a consumer reads; changes to any
/// other aspect of a program row never concern it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WatchFootprint {
    aspects: BTreeSet<(TableId, SchemaAspectId)>,
    equality: Option<(SchemaAspectId, i64)>,
}

impl WatchFootprint {
    /// Watches nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also watches `aspect` of the rows of `table`.
    pub fn with(mut self, table: TableId, aspect: SchemaAspectId) -> Self {
        self.aspects.insert((table, aspect));
        self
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
        let &(table, _) = self.aspects.first()?;
        (self.aspects.contains(&(table, aspect)) && self.aspects.last()?.0 == table)
            .then_some((table, aspect, key))
    }

    /// Whether a change to row `key` may tell the consumer a row it reads:
    /// a watched aspect of a program row, or the presence of a row of a
    /// table it watches, which a row's birth or removal changes.
    pub(crate) fn covers(&self, key: &RowKey) -> bool {
        let (table, aspect) = (key.entity().table(), key.aspect());
        key.cluster() < RESERVED_CLUSTERS
            && match aspect == PRESENCE {
                true => (self.aspects.iter()).any(|(watched, _)| *watched == table),
                false => self.aspects.contains(&(table, aspect)),
            }
    }
}
