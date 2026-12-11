//! Rights: what grants on the view's branch itself, and on its rows,
//! allow its audience, read at the head so a revocation reaches every
//! commit.

use worth_authz::{
    Ability, Access, Authorizer, BranchOperation, GrantTarget, RowDisclosure, RowRef, RowShape,
};

use worth_id::ScopeKey;

use super::lookup::DisclosedLookup;
use super::ReadView;
use crate::commit::MAIN;
use crate::constraints::Facts;
use crate::Error;

impl ReadView {
    /// Whether the audience holds `ability` on the view's branch itself —
    /// through a grant on the branch, not on one of its rows or scopes. A
    /// suspended principal holds nothing.
    pub fn allows_on_branch(&self, ability: Ability) -> Result<bool, Error> {
        self.on_branch(|access| access.check_branch(ability, self.branch).is_allowed())
    }

    /// [`Self::allows_on_branch`], refusing with the missing right on the
    /// view's branch when it does not.
    pub fn require_on_branch(&self, ability: Ability) -> Result<(), Error> {
        match self.allows_on_branch(ability)? {
            true => Ok(()),
            false => Err(Error::Authz(worth_authz::Error::MissingRight {
                principal: self.audience.principal(),
                ability,
                target: GrantTarget::Branch(self.branch),
            })),
        }
    }

    /// Whether the audience may exercise `ability` on `target` on the
    /// view's branch, decided as the door that exercises it decides: the
    /// branch itself through its branch grants and every gate
    /// [`Self::branch_admits`] names; a row it may see, or a fresh row of a
    /// scope, through its row grants, where a write also passes the
    /// branch's write gates. A row it may not see answers `false` exactly
    /// as one that does not exist, and so does another branch, which its
    /// own view answers for.
    pub fn permits(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        // A row it may see, or the scope a fresh row would join.
        let row: Result<RowRef, ScopeKey> = match target {
            GrantTarget::Branch(branch) => {
                return Ok(branch == self.branch
                    && self.allows_on_branch(ability)?
                    && self.branch_admits(ability)?)
            }
            GrantTarget::Scope(scope) => Err(scope),
            GrantTarget::Entity(entity) => match self.locate(entity)? {
                DisclosedLookup::Visible(at) => Ok(at.row()),
                DisclosedLookup::Hidden => return Ok(false),
            },
        };
        if ability == Ability::Write && !self.branch_admits(Ability::Write)? {
            return Ok(false);
        }
        self.on_branch(|access| match row {
            Ok(row) => Ok(access.check(ability, row)?.is_allowed()),
            Err(scope) => Ok(access.check_scope(ability, scope).is_allowed()),
        })?
    }

    /// Whether the view's branch admits `ability` exercised on it, beyond
    /// the right itself: the operation its protection may forbid, the
    /// other right its door also demands, and, to delete it, a branch that
    /// is neither `MAIN` nor under an open gesture. A write or commit is a
    /// direct write needing commit; a fork branches from it; a merge
    /// merges into it. Finding a branch to delete is the door's own read,
    /// decided for its reader's purpose, so it is not decided here.
    fn branch_admits(&self, ability: Ability) -> Result<bool, Error> {
        let (operation, also) = match ability {
            Ability::Write => (Some(BranchOperation::DirectWrite), Some(Ability::Commit)),
            Ability::Commit => (Some(BranchOperation::DirectWrite), None),
            Ability::Fork => (Some(BranchOperation::BranchFrom), None),
            Ability::Merge => (Some(BranchOperation::MergeInto), None),
            Ability::Delete => (Some(BranchOperation::Delete), None),
            Ability::Read
            | Ability::ReadSensitive
            | Ability::Reveal
            | Ability::Approve
            | Ability::Enter
            | Ability::Protect
            | Ability::BreakGlass
            | Ability::Custom(_) => (None, None),
        };
        if ability == Ability::Delete
            && (self.branch == MAIN || self.root.reference(self.branch)?.gesture.is_some())
        {
            return Ok(false);
        }
        if let Some(operation) = operation
            && !self
                .root
                .protection(self.branch)?
                .decide(operation)
                .is_allowed()
        {
            return Ok(false);
        }
        match also {
            Some(also) => self.allows_on_branch(also),
            None => Ok(true),
        }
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
