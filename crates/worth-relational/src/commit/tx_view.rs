//! A transaction's own read view: the head it began on, from the very root
//! its writes read, disclosed to its actor for the purpose it acts for. A
//! front door judges what its writer may see through this view, never
//! through a second snapshot that a commit landing in between could move.

use super::tx::Tx;
use crate::view::ReadView;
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
}
