//! A transaction's own read view: the head it began on, from the very root
//! its writes read, disclosed to its actor for the purpose it acts for. A
//! front door judges what its writer may see through this view, never
//! through a second snapshot that a commit landing in between could move,
//! and judges whether one row is visible through [`Tx::visible`], whose
//! reads join the transaction's read set.

use worth_authz::{Authorizer, Disclosure, RowRef, RowShape};
use worth_id::EntityId;

use super::ReadView;
use crate::commit::Tx;
use crate::rows::{directory_key, DirectoryRow};
use crate::Error;

impl Tx {
    /// The head this transaction began on as its actor (or the principal
    /// its program transition was authorized for) observes it, from the
    /// root it began on. Refused for any other unauthenticated
    /// transaction, which discloses to no one.
    pub fn view(&self) -> Result<ReadView, Error> {
        let audience = self.actor.or(self.observer).ok_or(Error::Schema(
            "an unauthenticated transaction has no audience to disclose to",
        ))?;
        ReadView::at(
            self.schema.clone(),
            self.base.clone(),
            audience,
            Some(self.reference.head),
        )
    }

    /// Whether `entity` exists on the head this transaction began on and
    /// its audience may see it there, as [`ReadView::exists`] answers it.
    /// Its placement and every authorization fact deciding it are read
    /// through the tracked drafts, so a commit that moves, deletes or
    /// hides the row since — or changes who may see it — refuses this one
    /// at the fence instead of letting it rebase onto a head where the
    /// writer could not see what it wrote.
    pub fn visible(&mut self, entity: EntityId) -> Result<bool, Error> {
        let audience = self.actor.or(self.observer).ok_or(Error::Schema(
            "an unauthenticated transaction has no audience to disclose to",
        ))?;
        let Some(placement) = self.rows.get_committed(&directory_key(entity))? else {
            return Ok(false);
        };
        let row = RowRef::new(entity, DirectoryRow::decode(&placement)?.scope);
        let policy = self.schema.policy().clone();
        let decided = self.with_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(audience)?;
            let shown = Disclosure::at_head(access).row(row, &RowShape::new([]))?;
            Ok::<_, worth_authz::Error>(shown.is_visible())
        })?;
        Ok(decided?)
    }
}
