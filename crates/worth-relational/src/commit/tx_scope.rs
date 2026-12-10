//! Where a transaction stands: the clock its commit takes, the head it
//! began on and the disclosure scope of one entity.

use worth_id::{EntityId, ScopeKey};

use super::tx::Tx;
use crate::rows::locate;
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
}
