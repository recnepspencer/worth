//! Branch-level rights: what grants on the view's branch itself allow its
//! audience, read at the head so a revocation reaches every commit.

use worth_authz::{Ability, Access, Authorizer, RowDisclosure, RowShape};

use super::ReadView;
use crate::constraints::Facts;
use crate::Error;

impl ReadView {
    /// Whether the audience holds `ability` on the view's branch itself —
    /// through a grant on the branch, not on one of its rows or scopes. A
    /// suspended principal holds nothing.
    pub fn allows_on_branch(&self, ability: Ability) -> Result<bool, Error> {
        self.on_branch(|access| access.check_branch(ability, self.branch).is_allowed())
    }

    /// How the audience observes a record of `shape` held on the view's
    /// branch itself rather than in one of its rows (a commit's account, a
    /// home record): decided by [`RowDisclosure::for_branch`] from the
    /// grants on the branch, read at the head. `None` unless the audience
    /// may enter the branch, which discloses no such record.
    pub fn branch_disclosure(&self, shape: &RowShape) -> Result<Option<RowDisclosure>, Error> {
        self.on_branch(|access| {
            (access
                .check_branch(Ability::Enter, self.branch)
                .is_allowed())
            .then(|| RowDisclosure::for_branch(access, self.branch, shape))
        })
    }

    fn on_branch<T>(&self, decide: impl FnOnce(&Access<'_>) -> T) -> Result<T, Error> {
        let head = Facts::new(&self.root.home_rows, &self.head.snapshot.rows);
        let decided = (|| {
            let membership = self.root.membership.of(&self.root.home_rows)?;
            let access = Authorizer::new(&head, self.schema.policy())
                .with_membership_closure(membership)
                .access(self.audience)?;
            Ok(decide(&access))
        })();
        head.settle()?;
        decided
    }
}
