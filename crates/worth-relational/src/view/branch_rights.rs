//! Branch-level rights: what grants on the view's branch itself allow its
//! audience, read at the head so a revocation reaches every commit.

use worth_authz::{Ability, Authorizer};

use super::ReadView;
use crate::constraints::Facts;
use crate::Error;

impl ReadView {
    /// Whether the audience holds `ability` on the view's branch itself —
    /// through a grant on the branch, not on one of its rows or scopes. A
    /// suspended principal holds nothing.
    pub fn allows_on_branch(&self, ability: Ability) -> Result<bool, Error> {
        let head = Facts::new(&self.root.home_rows, &self.head.snapshot.rows);
        let decided = (|| {
            let membership = self.root.membership.of(&self.root.home_rows)?;
            let access = Authorizer::new(&head, self.schema.policy())
                .with_membership_closure(membership)
                .access(self.audience)?;
            Ok(access.check_branch(ability, self.branch).is_allowed())
        })();
        head.settle()?;
        decided
    }
}
