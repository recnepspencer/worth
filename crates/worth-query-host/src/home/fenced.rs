//! The one door every front-door read takes into the spine: a read view of
//! a branch for one principal together with the authority posture it was
//! disclosed under, both from the same root. The posture is the spine's
//! own ([`worth_relational::AuthorityPosture`]): the host keeps no record
//! of authority, so nothing here can drift from the rows that decide.

use worth_authz::{Ability, GrantTarget, RowDisclosure, RowShape};
use worth_home::{CommitPreview, ReleaseFence};
use worth_id::{BranchId, CommitId};
use worth_relational::{AuthorityPosture, ReadView, Reader};

use super::Core;
use crate::{Error, Unknown};
use worth_value::Timestamp;

/// Whether `error` is the refusal [`Core::open_view`] and
/// [`Core::require`] give for `ability` on `branch`.
fn refuses(error: &Error, branch: BranchId, ability: Ability) -> bool {
    matches!(error, Error::Authz(refused) if matches!(**refused, worth_authz::Error::MissingRight {
        ability: needed,
        target: GrantTarget::Branch(on),
        ..
    } if needed == ability && on == branch))
}

/// A digest of one principal's disclosure posture on one branch: equal
/// for two reads exactly when the same authority decides them, whatever
/// data either reads. Authority about other principals never moves it; a
/// grant, revocation, membership, status or protection change that reaches
/// this principal on this branch, or one of its grant windows opening or
/// lapsing, always does. Under a policy that inherits or withholds through
/// relation edges, it also names the commit that last added, removed or
/// changed such an edge, or moved an existing entity to another place, on
/// the branch. Any other commit leaves it, including one that creates,
/// rewrites or deletes entities, which touches no edge. Caches keyed by it
/// never leak across audiences or across a revocation.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DisclosureFingerprint([u8; 32]);

impl DisclosureFingerprint {
    pub fn bytes(self) -> [u8; 32] {
        self.0
    }
}

impl From<AuthorityPosture> for DisclosureFingerprint {
    fn from(posture: AuthorityPosture) -> Self {
        Self(posture.bytes())
    }
}

/// A view and the posture it was disclosed under, from one root.
pub(crate) struct Fenced {
    pub(crate) posture: DisclosureFingerprint,
    pub(crate) view: ReadView,
}

impl Fenced {
    /// Where this view stands, to diff from later.
    pub(crate) fn mark(&self) -> Mark {
        Mark {
            branch: self.view.branch(),
            commit: self.view.commit(),
            posture: self.posture,
        }
    }

    /// Refuses unless the view's audience holds `ability` on its branch
    /// itself, decided on the root the view already reads.
    pub(crate) fn require(&self, ability: Ability) -> Result<(), Error> {
        Ok(self.view.require_on_branch(ability)?)
    }

    /// How the audience observes a record of `shape` held on the branch
    /// itself (a home record), through the one disclosure of a branch
    /// record; refused, as the door refuses, unless it may enter.
    pub(crate) fn branch_disclosure(&self, shape: &RowShape) -> Result<RowDisclosure, Error> {
        let view = &self.view;
        let disclosure = view.branch_disclosure(shape)?;
        disclosure
            .ok_or_else(|| missing(view.audience().principal(), Ability::Enter, view.branch()))
    }
}

fn missing(principal: worth_id::EntityId, ability: Ability, branch: BranchId) -> Error {
    worth_authz::Error::MissingRight {
        principal,
        ability,
        target: GrantTarget::Branch(branch),
    }
    .into()
}

/// A commit a front door last answered from, on the branch it read it
/// on, and the posture it was disclosed under then: what a later answer
/// diffs from, on that branch or on any other the reader moved to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Mark {
    pub(crate) branch: BranchId,
    pub(crate) commit: CommitId,
    pub(crate) posture: DisclosureFingerprint,
}

/// Whether a diff from `from` to `to` tells every row the two disclose
/// apart: always on one branch; across two only when one authority basis
/// decides both (no branch-scoped authority that differs, and a policy
/// that reads no relation edges), since a row both hold alike is never
/// visited. Decided from the reader's own authority and the policy alone,
/// never from rows it may not see, so answering it tells nothing hidden.
pub(crate) fn discloses_alike(from: &ReadView, to: &ReadView) -> Result<bool, Error> {
    if from.branch() == to.branch() {
        return Ok(true);
    }
    Ok(match (from.disclosure_basis()?, to.disclosure_basis()?) {
        (Some(from), Some(to)) => from == to,
        (None, _) | (_, None) => false,
    })
}

impl Core {
    /// `actor`'s view of `mark`'s commit on its branch, with the posture
    /// it discloses under now, when `actor` may still read it there;
    /// `None` otherwise. What answers from it decides whether that posture
    /// must still be `mark`'s: a fold or memo that skips rows no write
    /// touched must, while a change stream, which learns of authority
    /// moves as lags, must not, or a hidden relation move would reset it.
    pub(crate) fn reopen(&self, mark: Mark, actor: Reader) -> Result<Option<Fenced>, Error> {
        self.try_open_view(mark.branch, actor, Some(mark.commit))
    }

    /// The one read door: `actor`'s view of `branch`, at its head or at
    /// `at` fenced by the head's rights, with the posture it was disclosed
    /// under, refused unless `actor` may enter the branch. Entering
    /// discloses no row; which rows the view shows its row grants alone
    /// decide. A branch the home does not hold refuses exactly as one the
    /// actor may not enter, so the refusal never tells which.
    pub(crate) fn open_view(
        &self,
        branch: BranchId,
        actor: Reader,
        at: Option<CommitId>,
    ) -> Result<Fenced, Error> {
        let view = self.decide(branch, actor, at, Ability::Enter)?;
        let posture = view.posture()?.into();
        Ok(Fenced { posture, view })
    }

    /// `actor`'s view of the settled head `preview` would publish, with
    /// the posture it discloses under there, refused unless `actor` may
    /// enter the branch on that head.
    pub(crate) fn preview_view(
        &self,
        preview: &CommitPreview,
        actor: Reader,
    ) -> Result<Fenced, Error> {
        let view = preview.view(actor)?;
        view.require_on_branch(Ability::Enter)?;
        let posture = view.posture()?.into();
        Ok(Fenced { posture, view })
    }

    /// The host's one release door ([`worth_home::Home::release_after`]):
    /// runs `compute` and hands over what it answered, a refusal in the
    /// caller's own type included, only once `fence` judges every view
    /// behind it still releasable to `deadline`; otherwise
    /// [`Error::ReleaseUnavailable`], however `compute` ended.
    pub(crate) fn release_after<T, E: From<Error>>(
        &self,
        fence: ReleaseFence<'_>,
        deadline: Option<Timestamp>,
        compute: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        match self
            .rel
            .release_after::<_, Error>(fence, deadline, || Ok(compute()))
        {
            Ok(answer) => answer,
            Err(withheld) => Err(withheld.into()),
        }
    }

    /// [`Self::release_after`] of a synchronous answer read through `view`
    /// alone.
    pub(crate) fn release_through<T>(
        &self,
        view: &ReadView,
        compute: impl FnOnce() -> Result<T, worth_relational::Error>,
    ) -> Result<T, Error> {
        self.release_after(ReleaseFence::Views(&[view]), None, || Ok(compute()?))
    }

    /// Refuses unless `actor` holds `ability` on `branch` itself, through
    /// a grant on the branch rather than on one of its rows; decided on
    /// one root, and a branch that does not exist refuses alike.
    pub(crate) fn require(
        &self,
        branch: BranchId,
        actor: Reader,
        ability: Ability,
    ) -> Result<(), Error> {
        self.decide(branch, actor, None, ability).map(drop)
    }

    /// Shared capability probe. Only row and scope targets depend on the
    /// caller's selected branch. Branch targets name their own gate.
    pub(crate) fn may(
        &self,
        actor: Reader,
        selected: impl FnOnce() -> Result<BranchId, Error>,
        ability: Ability,
        target: GrantTarget,
    ) -> Result<bool, Error> {
        self.require_open()?;
        let (branch, gate) = match target {
            GrantTarget::Branch(branch) => {
                // Delete must also find the branch as the caller reads it.
                if ability == Ability::Delete && self.try_open_view(branch, actor, None)?.is_none()
                {
                    return Ok(false);
                }
                (branch, ability)
            }
            GrantTarget::Entity(_) | GrantTarget::Scope(_) => {
                let gate = if matches!(
                    ability,
                    Ability::Read
                        | Ability::ReadSensitive
                        | Ability::Reveal
                        | Ability::Enter
                        | Ability::Custom(_)
                ) {
                    Ability::Enter
                } else {
                    Ability::Commit
                };
                (selected()?, gate)
            }
        };
        // Only a fork that names its protection is made for a purpose.
        let actor = if ability == Ability::Fork {
            Reader::new(actor.principal())
        } else {
            actor
        };
        match self.decide(branch, actor, None, gate) {
            Ok(view) => self.release_through(&view, || view.permits(ability, target)),
            Err(refused) if refuses(&refused, branch, gate) => Ok(false),
            Err(other) => Err(other),
        }
    }

    /// [`Self::open_view`], or `None` when it refuses only because
    /// `actor` may not enter `branch`, the home holds no such branch, or
    /// `at` is outside its history: the three answer alike.
    pub(crate) fn try_open_view(
        &self,
        branch: BranchId,
        actor: Reader,
        at: Option<CommitId>,
    ) -> Result<Option<Fenced>, Error> {
        match Unknown::Commit.absent(self.open_view(branch, actor, at)) {
            Err(refused) if refuses(&refused, branch, Ability::Enter) => Ok(None),
            answer => answer,
        }
    }

    fn decide(
        &self,
        branch: BranchId,
        actor: Reader,
        at: Option<CommitId>,
        ability: Ability,
    ) -> Result<ReadView, Error> {
        let opened =
            Unknown::Branch.absent(self.rel.view(branch, actor, at).map_err(Error::from))?;
        let view = opened.ok_or_else(|| missing(actor.principal(), ability, branch))?;
        view.require_on_branch(ability)?;
        Ok(view)
    }

    /// `principal`'s disclosure posture on `branch` now, without a view:
    /// what a reader holding an older view compares against to learn
    /// whether it must be disclosed afresh.
    pub(crate) fn posture(
        &self,
        reader: impl Into<Reader>,
        branch: BranchId,
    ) -> Result<DisclosureFingerprint, Error> {
        Ok(self.rel.posture(branch, reader)?.into())
    }
}

/// One authorized journal head, visible branch names and their next invalidation.
// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectionRevision {
    pub catalog: Vec<(String, BranchId)>,
    pub branch: BranchId,
    pub head: CommitId,
    pub access: DisclosureFingerprint,
    pub until: Option<Timestamp>,
}

impl InspectionRevision {
    /// Journal growth alone does not invalidate an authorized snapshot.
    pub fn same_authority(&self, other: &Self) -> bool {
        self.branch == other.branch
            && self.access == other.access
            && self.until == other.until
            && self.catalog == other.catalog
    }

    /// Clock time participates in the same invalidation as journal changes.
    pub fn elapsed(&self, now: Timestamp) -> bool {
        self.until.is_some_and(|until| until.is_expired_at(now))
    }
}
