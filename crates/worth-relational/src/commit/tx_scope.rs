//! Where a transaction stands: the clock its commit takes, the disclosure
//! scope of one entity, every entity of one table with its scope, for
//! checks that read a whole partition or table, and every entity it wrote
//! with where it stood before, for checks re-run over a transaction the
//! spine built (a merge, a pick, a revert).

use std::collections::BTreeSet;

use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::Value;

use super::tx::Tx;
use crate::rows::{aspect_key, directory_key, locate, DirectoryRow, RowSpace};
use crate::Error;

/// One entity a transaction wrote a row of: its placement on the head the
/// transaction began on, and as the transaction sees it now.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovedEntity {
    pub entity: EntityId,
    pub before: Option<ScopeKey>,
    pub after: Option<ScopeKey>,
}

impl Tx {
    /// The branch clock the commit takes when it lands on the head this
    /// transaction began on; a commit replayed onto a moved head takes a
    /// later one.
    pub fn commit_clock(&self) -> u64 {
        self.reference.clock + 1
    }

    /// The head this transaction began on.
    pub fn base_head(&self) -> worth_id::CommitId {
        self.reference.head
    }

    /// The disclosure scope `entity` is placed in as this action sees it;
    /// `None` when it does not exist on the branch.
    pub fn scope_of(&mut self, entity: EntityId) -> Result<Option<ScopeKey>, Error> {
        Ok(locate(&mut self.rows, entity)?.map(|placement| placement.scope))
    }

    /// Every entity of `table` as this action sees it, with its scope, in
    /// id order. The read is tracked as a range, so a concurrent create or
    /// delete in the table refuses this commit.
    pub fn table_entities(&mut self, table: TableId) -> Result<Vec<(EntityId, ScopeKey)>, Error> {
        let range = directory_key(EntityId::new(table, 0, 0))
            ..=directory_key(EntityId::new(table, u64::MAX, u32::MAX));
        let mut found = Vec::new();
        let mut corrupt = false;
        self.rows
            .scan(&range, |key, cell| match DirectoryRow::decode(cell) {
                Ok(placement) => found.push((key.entity(), placement.scope)),
                Err(_) => corrupt = true,
            })?;
        match corrupt {
            true => Err(Error::Corrupt("entity directory row")),
            false => Ok(found),
        }
    }

    /// Every entity this transaction wrote a row of (an aspect, its
    /// placement or an edge out of or into it), ascending, with where it
    /// stood on the head it began on and where it stands now. Reading
    /// them records no dependency: the transaction's own writes decide it.
    pub fn moved_entities(&mut self) -> Result<Vec<MovedEntity>, Error> {
        let entities: BTreeSet<EntityId> =
            self.rows.written().iter().map(|key| key.entity()).collect();
        let mut moved = Vec::with_capacity(entities.len());
        for entity in entities {
            moved.push(MovedEntity {
                entity,
                before: placed(self.rows.base(), entity)?.map(|found| found.scope),
                after: self.scope_of(entity)?,
            });
        }
        Ok(moved)
    }

    /// `aspect` of `entity` on the head this transaction began on, before
    /// any of its writes; `None` when either is absent there.
    pub fn base_get(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        let base = self.rows.base();
        let Some(placement) = placed(base, entity)? else {
            return Ok(None);
        };
        Ok(base
            .get(&aspect_key(placement, entity, aspect))?
            .map(|row| row.cell().to_vec()))
    }
}

fn placed(rows: &RowSpace, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
    rows.get(&directory_key(entity))?
        .map(|row| DirectoryRow::decode(row.cell()))
        .transpose()
}
