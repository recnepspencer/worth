//! Rights: what grants on the view's branch itself, and on its rows,
//! allow its audience, read at the head so a revocation reaches every
//! commit.

use worth_authz::{
    Ability, Access, Authorizer, BranchOperation, GrantTarget, RowDisclosure, RowRef, RowShape,
};

use worth_id::ScopeKey;

use super::lookup::DisclosedLookup;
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

    /// Whether the audience may exercise `ability` on `target` on the
    /// view's branch, decided as the door that exercises it decides: the
    /// branch itself through its branch grants; a row it may see, or a
    /// fresh row of a scope, through its row grants, where a write also
    /// needs commit on the branch and a branch open to direct writes. A
    /// row it may not see answers `false` exactly as one that does not
    /// exist, and so does another branch, which its own view answers for.
    pub fn permits(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        // A row it may see, or the scope a fresh row would join.
        let row: Result<RowRef, ScopeKey> = match target {
            GrantTarget::Branch(branch) => {
                return Ok(branch == self.branch && self.allows_on_branch(ability)?)
            }
            GrantTarget::Scope(scope) => Err(scope),
            GrantTarget::Entity(entity) => match self.locate(entity)? {
                DisclosedLookup::Visible(at) => Ok(at.row()),
                DisclosedLookup::Hidden => return Ok(false),
            },
        };
        if ability == Ability::Write {
            let protection = self.root.protection(self.branch)?;
            if !protection.decide(BranchOperation::DirectWrite).is_allowed()
                || !self.allows_on_branch(Ability::Commit)?
            {
                return Ok(false);
            }
        }
        self.on_branch(|access| match row {
            Ok(row) => Ok(access.check(ability, row)?.is_allowed()),
            Err(scope) => Ok(access.check_scope(ability, scope).is_allowed()),
        })?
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
