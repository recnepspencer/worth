//! Rights: what grants on the view's branch itself, and on its rows,
//! allow its audience, read at the head so a revocation reaches every
//! commit. A branch's own rights are decided once, on a root, for a view
//! and for the door that exercises them on the root it publishes onto
//! ([`require_branch_right`]) alike.

use worth_authz::{
    Ability, Access, Audience, Authorizer, BranchOperation, GrantTarget, RowDisclosure, RowRef,
    RowShape,
};

use worth_id::{BranchId, ScopeKey};

use super::lookup::DisclosedLookup;
use super::next_boundary;
use super::ReadView;
use crate::commit::{DbRoot, Tx, MAIN};
use crate::constraints::Facts;
use crate::rows::RowCursor;
use crate::schema::Schema;
use crate::Error;

impl ReadView {
    /// All branch rows and their sensitive fields, judged solely by the
    /// Home ACL. The selected commit and head share the same Home facts.
    pub fn has_unrestricted_read_disclosure(&self, home_records: bool) -> Result<bool, Error> {
        // Unnamed relational schemas admit ungoverned placements.
        if self.schema.program_name().is_none() {
            return Ok(false);
        }
        on_branch(&self.root, &self.schema, self.audience, false, |access| {
            access
                .has_unrestricted_read_disclosure(home_records, self.schema.has_sensitive_fields())
        })
    }

    /// Scope declarations only grow. An unrelated subject declaring a
    /// scope changes coverage without changing this reader's posture.
    pub fn same_disclosure_scopes(&self, other: &DbRoot) -> Result<bool, Error> {
        use crate::rows::{RowKey, Scope, SystemCluster};
        let range = RowKey::cluster_range(Scope::Home, SystemCluster::DisclosureScopes.id());
        Ok(self.root.home_rows.range_stamp(&range)? == other.home_rows.range_stamp(&range)?)
    }

    /// The branch head token and whether it is speculative, both from
    /// this view's root, even when the selected commit is historical.
    pub fn branch_head(&self) -> Result<(crate::ExpectedHeadToken, bool), Error> {
        self.require_on_branch(Ability::Enter)?;
        let reference = self.root.reference(self.branch)?;
        Ok((reference.token(self.root.home), reference.is_speculative()))
    }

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
        self.permits_in(ability, target, false)
    }

    /// Like [`Self::permits`], deciding what the audience may act on rather
    /// than disclose: an entity is still located under the full audience,
    /// while the target ability is checked with [`Access::acting`], so a
    /// purpose-bound allow opens only disclosing rights.
    pub fn permits_acting(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        self.permits_in(ability, target, true)
    }

    fn permits_in(
        &self,
        ability: Ability,
        target: GrantTarget,
        acting: bool,
    ) -> Result<bool, Error> {
        // A row it may see, or the scope a fresh row would join.
        let row: Result<RowRef, ScopeKey> = match target {
            GrantTarget::Branch(branch) => {
                return Ok(branch == self.branch
                    && branch_permits(&self.root, &self.schema, self.audience, ability, acting)?)
            }
            GrantTarget::Scope(scope) => Err(scope),
            GrantTarget::Entity(entity) => match self.locate(entity)? {
                DisclosedLookup::Visible(at) => Ok(at.row()),
                DisclosedLookup::Hidden => return Ok(false),
            },
        };
        if ability == Ability::Write
            && !admits(&self.root, &self.schema, self.audience, Ability::Write)?
        {
            return Ok(false);
        }
        match row {
            Ok(row) => {
                let needed = worth_authz::Rights::NONE.with(ability);
                self.disclose_commit_in(&self.selected, acting, |disclosure| {
                    Ok(disclosure.allows(row, needed)?)
                })
            }
            Err(scope) => self.on_branch_in(acting, |access| {
                access.check_scope(ability, scope).is_allowed()
            }),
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
        self.on_branch_in(false, decide)
    }

    fn on_branch_in<T>(
        &self,
        acting: bool,
        decide: impl FnOnce(&Access<'_>) -> T,
    ) -> Result<T, Error> {
        let home = RowCursor::new(&self.root.home_rows);
        let rows = RowCursor::new(&self.head.snapshot.rows);
        let head = self.head_facts(&home, &rows)?;
        decide_on_head(
            &self.root,
            &self.schema,
            self.audience,
            &head,
            acting,
            decide,
        )
    }
}

impl Tx {
    /// Refuses unless `principal` holds `ability` on `branch` itself at
    /// `at`, decided on the grants, memberships and standing committed when
    /// this transaction began. Every fact read joins its read set and the
    /// commit is fenced to the next grant boundary, so a revocation,
    /// suspension or lapse landing before the seal refuses the commit and
    /// the caller, run again, is refused here.
    pub fn require_branch_ability(
        &mut self,
        (principal, at): (worth_id::EntityId, worth_value::Timestamp),
        branch: BranchId,
        ability: Ability,
    ) -> Result<(), Error> {
        self.require_branch_access(Audience::new(principal, branch, at), branch, ability)
    }

    pub(crate) fn require_branch_access(
        &mut self,
        audience: Audience,
        branch: BranchId,
        ability: Ability,
    ) -> Result<(), Error> {
        self.base.reference(branch)?;
        let principal = audience.principal();
        let policy = self.schema.policy().clone();
        let allowed = self.with_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(audience)?;
            Ok::<_, worth_authz::Error>(access.check_branch(ability, branch).is_allowed())
        })??;
        self.retain_boundary(next_boundary(&self.base, audience)?);
        match allowed {
            true => Ok(()),
            false => Err(Error::Authz(worth_authz::Error::MissingRight {
                principal,
                ability,
                target: GrantTarget::Branch(branch),
            })),
        }
    }
}

/// Refuses `actor`, when one is bound, unless it may exercise `ability`
/// on its branch itself as `root` holds it: decided as
/// [`ReadView::permits`] decides a branch target, by the door exercising
/// it on the very root it publishes onto, so a revocation landing after a
/// front door's own check still refuses it.
pub fn require_branch_right(
    root: &DbRoot,
    schema: &Schema,
    actor: Option<Audience>,
    ability: Ability,
) -> Result<(), Error> {
    match actor {
        Some(actor) if !branch_permits(root, schema, actor, ability, false)? => {
            Err(Error::Authz(worth_authz::Error::MissingRight {
                principal: actor.principal(),
                ability,
                target: GrantTarget::Branch(actor.branch()),
            }))
        }
        Some(_) | None => Ok(()),
    }
}

/// Whether `audience` holds `ability` on its branch and the branch admits
/// it exercised there.
fn branch_permits(
    root: &DbRoot,
    schema: &Schema,
    audience: Audience,
    ability: Ability,
    acting: bool,
) -> Result<bool, Error> {
    Ok(
        allows(root, schema, audience, ability, acting)?
            && admits(root, schema, audience, ability)?,
    )
}

/// Whether `audience` holds `ability` on its branch itself — through a
/// grant on the branch, not on one of its rows or scopes.
fn allows(
    root: &DbRoot,
    schema: &Schema,
    audience: Audience,
    ability: Ability,
    acting: bool,
) -> Result<bool, Error> {
    on_branch(root, schema, audience, acting, |access| {
        access.check_branch(ability, audience.branch()).is_allowed()
    })
}

/// Whether the audience's branch admits `ability` exercised on it, beyond
/// the right itself: the operation its protection may forbid, the other
/// right its door also demands, and, to delete it, a branch that is
/// neither `MAIN` nor under an open gesture. A write or commit is a direct
/// write needing commit; a fork branches from it; a merge merges into it.
/// Finding a branch to delete is the door's own read, decided for its
/// reader's purpose, so it is not decided here.
fn admits(
    root: &DbRoot,
    schema: &Schema,
    audience: Audience,
    ability: Ability,
) -> Result<bool, Error> {
    let branch = audience.branch();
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
    if ability == Ability::Delete && (branch == MAIN || root.reference(branch)?.gesture.is_some()) {
        return Ok(false);
    }
    if let Some(operation) = operation
        && !(schema.enforced(root.protection(branch)?).decide(operation)).is_allowed()
    {
        return Ok(false);
    }
    match also {
        Some(also) => allows(root, schema, audience, also, false),
        None => Ok(true),
    }
}

/// Decides `decide` on the audience's access as `root` holds it at its
/// branch's head.
fn on_branch<T>(
    root: &DbRoot,
    schema: &Schema,
    audience: Audience,
    acting: bool,
    decide: impl FnOnce(&Access<'_>) -> T,
) -> Result<T, Error> {
    let at = root.head(audience.branch())?;
    let home = RowCursor::new(&root.home_rows);
    let rows = RowCursor::new(&at.snapshot.rows);
    let head = Facts::new(&home, &rows);
    // Use the indexed membership walk at admission. A cold writer must
    // never build a closure over every unrelated principal to fork.
    let result = Authorizer::new(&head, schema.policy())
        .access(audience)
        .map(|access| {
            let access = if acting { access.acting() } else { access };
            decide(&access)
        });
    head.settle()?;
    Ok(result?)
}

fn decide_on_head<T>(
    root: &DbRoot,
    schema: &Schema,
    audience: Audience,
    head: &super::ViewFacts<'_>,
    acting: bool,
    decide: impl FnOnce(&Access<'_>) -> T,
) -> Result<T, Error> {
    let decided = (|| {
        let membership = root.membership.of(&root.home_rows)?;
        let access = Authorizer::new(head, schema.policy())
            .with_membership_closure(membership)
            .access(audience)?;
        let access = if acting { access.acting() } else { access };
        Ok(decide(&access))
    })();
    head.settle()?;
    decided
}
