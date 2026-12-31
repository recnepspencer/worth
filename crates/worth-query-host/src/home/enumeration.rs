//! What an owner's attempt enumerates of the home's grants.

use worth_authz::{Grant, GrantTarget};

use super::GovernanceTx;
use crate::Error;

impl<P, const WRITE: bool> GovernanceTx<'_, P, WRITE> {
    /// Every installed grant on this target in grant-id order, including
    /// grants outside their validity windows.
    pub fn list_grants(&mut self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        Ok(self.tx.list_grants(target)?)
    }
}
