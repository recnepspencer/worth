//! Where a transaction stands: the clock its commit takes, the disclosure
//! scope of one entity, and every entity of one table with its scope, for
//! checks that read a whole partition or table.

use worth_id::{EntityId, ScopeKey, TableId};

use super::tx::Tx;
use crate::constraints::{directory_key, locate};
use crate::rows::DirectoryRow;
use crate::Error;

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
}
