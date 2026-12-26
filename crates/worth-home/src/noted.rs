//! Branch movements that carry global records in their own root delta: a fork and the records
//! naming it, a deletion and the records forgetting it, land together or not at all, so a crash
//! or a refusal never leaves a branch its records do not describe, or a record naming a branch
//! that is gone. The records are edited against the root the movement publishes onto.

mod edits;
use super::{
    publish::Receipt,
    record_edit::{governing, Records},
    Home, RecordChange,
};
use crate::Error;
use worth_authz::{Ability, Audience, BranchOperation, BranchProtection, ProtectionRule};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{
    admit, fork_plane, protection_key, require_branch_right, require_branch_unmoved,
    BranchSharingRow, DbRoot, DeleteBranchOp, DurabilityPolicy, ExpectedHeadToken,
    ExpectedSharingToken, ForkGrantCeiling, ForkHistoryLineOp, ForkOp, GatePass, GatedOp,
    LoggedWrite, RefOp, RootDelta, WriteRecordsOp,
};

pub enum ForkNote {
    None,
    Name(String),
    /// A line continuing `parent`: the source itself, or the line a
    /// bookmark was taken on when the source is its pin. `parent`'s rights
    /// cover the fork while it stands, and any other parent is refused.
    HistoryLine {
        parent: BranchId,
        forked_at: Option<CommitId>,
    },
    Bookmark(String),
}

pub enum DeleteNote {
    None,
    Name(String),
    /// The name the branch holds, whatever it is; refused when it holds none.
    Held,
    Bookmark(String),
}

/// The protection a fork is born with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForkProtection {
    /// Its source's protection; refused when the source forbids branching.
    Inherit,
    /// `protection`, whatever its source's; refused when the source forbids branching.
    Set(BranchProtection),
    /// Home-authorized durable fork with external effects and keyed records.
    Feature(BranchProtection, worth_relational::Reader),
    /// Durable environment bound to the reader captured at admission.
    Environment(BranchProtection, worth_relational::Reader),
    /// A line of the source's own history: every branch grant and the source's protection, its
    /// governing policy included, except `forbid_delete` (retention and bookmark removal must be
    /// able to delete it), unclamped. It copies nothing the source does not already expose to
    /// the same principals, so a source that forbids branching still keeps its own history.
    HistoryLine,
}

/// How one fork is made.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ForkPlan {
    pub durability: DurabilityPolicy,
    pub ceiling: ForkGrantCeiling,
    pub protection: ForkProtection,
    /// The principal forking, who must hold fork on the source as the root the fork publishes
    /// onto holds it; `None` for a fork no principal makes. A history line belongs to whoever
    /// may move the line it continues, so it needs commit there instead, and is always recorded
    /// as that line's or as a bookmark.
    pub by: Option<EntityId>,
}

/// A fork of `durability` with every branch grant and the protection of
/// its source, made by no principal.
impl From<DurabilityPolicy> for ForkPlan {
    fn from(durability: DurabilityPolicy) -> Self {
        Self {
            durability,
            ceiling: ForkGrantCeiling::inherit_all(),
            protection: ForkProtection::Inherit,
            by: None,
        }
    }
}
impl Home {
    /// Forks a new branch at `from`'s head under `plan` (a bare durability inherits every branch
    /// grant and the source's protection), writing in the same delta the records `note` answers
    /// for the new branch and the head it forked at. The fork receives its protection and its
    /// branch grants, each allow clamped to the plan's ceiling, in its own delta; later changes
    /// to either branch's grants or protection, and any undo of either, never reach the other. A
    /// history line is its own lifecycle operation: no protection flag of its source refuses it.
    /// A plan made [`by`](ForkPlan::by) a principal is refused unless it holds its right as the
    /// root the fork publishes onto holds it, so no revocation slips between a front door's
    /// check and the fork. On an inert source the note can only name this new branch or register
    /// its history entry.
    pub fn fork(
        &self,
        from: BranchId,
        plan: impl Into<ForkPlan>,
        note: ForkNote,
    ) -> Result<BranchId, Error> {
        let plan = plan.into();
        match plan.protection {
            ForkProtection::HistoryLine => {
                let pass = admit::<ForkHistoryLineOp>(&self.shared.admission)?;
                self.fork_with(&pass, from, plan, note)
            }
            ForkProtection::Inherit
            | ForkProtection::Feature(..)
            | ForkProtection::Set(_)
            | ForkProtection::Environment(..) => {
                let pass = admit::<ForkOp>(&self.shared.admission)?;
                self.fork_with(&pass, from, plan, note)
            }
        }
    }
    fn fork_with<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        from: BranchId,
        plan: ForkPlan,
        note: ForkNote,
    ) -> Result<BranchId, Error> {
        self.publish_change(pass, self.lanes(&[from])?, |root, limits| {
            pass.clear(from, root.protection(from)?)?;
            if let ForkProtection::Environment(_, reader) | ForkProtection::Feature(_, reader) =
                plan.protection
            {
                if plan.by != Some(reader.principal())
                    || plan.durability != DurabilityPolicy::PowerLossDurable
                {
                    return Err(Error::Schema("durable fork binding"));
                }
                let audience = reader.on(from, self.now()?);
                limits.branch = Some((audience, Ability::Fork));
                require_branch_right(root, &self.shared.schema, Some(audience), Ability::Fork)?;
            } else if plan.protection == ForkProtection::HistoryLine {
                self.require_line(root, (from, &note), plan.by, limits)?;
            } else {
                self.require_right(root, (from, plan.by), Ability::Fork, limits)?;
            }
            let branch = BranchId::new(root.next_branch);
            let ceiling = match plan.protection {
                ForkProtection::HistoryLine => ForkGrantCeiling::inherit_all(),
                ForkProtection::Inherit
                | ForkProtection::Feature(..)
                | ForkProtection::Set(_)
                | ForkProtection::Environment(..) => plan.ceiling,
            };
            let protection = match plan.protection {
                ForkProtection::Inherit => None,
                ForkProtection::Feature(protection, _)
                | ForkProtection::Set(protection)
                | ForkProtection::Environment(protection, _) => {
                    self.admit_protection(protection)?;
                    Some(protection)
                }
                ForkProtection::HistoryLine => Some(history_protection(root, from)?),
            };
            let pinned = matches!(note, ForkNote::Bookmark(_));
            let history = plan.protection == ForkProtection::HistoryLine;
            let home = opening_rows(
                root,
                (from, branch),
                protection,
                (note, history),
                Vec::new(),
            )?;
            let opened = RefOp::OpenRef {
                feature: matches!(plan.protection, ForkProtection::Feature(..)),
                origin: worth_authz::RefOrigin::BranchHead,
                branch,
                from,
                durability: plan.durability,
                gesture_of: None,
                pinned,
                ceiling,
            };
            Ok((RootDelta::transaction(vec![opened], home), branch))
        })
    }
    /// Deletes `branch`, writing the records `note` edits in the same delta. Bound to a
    /// principal by `by`, it is refused unless that principal holds delete on the branch as the
    /// root the deletion publishes onto holds it; to remove a bookmark, commit on the line it
    /// was taken on. Notes may only retire this branch's name or its bookmark and the matching
    /// index; a bookmark's pin is deleted only with its bookmark. A history line is retired by
    /// [`Home::retire_history_line`] instead.
    pub fn delete_branch(
        &self,
        branch: BranchId,
        by: Option<EntityId>,
        note: DeleteNote,
    ) -> Result<Receipt, Error> {
        self.delete_seen(branch, by, note, None, None)
    }
    /// Deletes `branch` and appends `write`'s home-row updates in the same
    /// atomic WAL frame.
    pub fn delete_branch_with_writes(
        &self,
        branch: BranchId,
        by: Option<EntityId>,
        note: DeleteNote,
        write: crate::proposal::PublicationWrite,
    ) -> Result<Receipt, Error> {
        self.delete_seen(branch, by, note, None, Some(write))
    }
    /// [`Home::delete_branch`] of a named branch, with its name, only while it is still at `head`
    /// and carries the grants `sharing` saw. Both are decided on the root the deletion publishes
    /// onto, so a commit, a protection change or a grant landing first refuses it
    /// ([`Error::HeadMoved`], [`Error::SharingMoved`]) and one landing after finds no branch. An
    /// ID is never reused, so a branch that took a deleted one's name is never reached by it.
    pub fn delete_branch_expected(
        &self,
        branch: BranchId,
        by: Option<EntityId>,
        head: &ExpectedHeadToken,
        sharing: &ExpectedSharingToken,
    ) -> Result<Receipt, Error> {
        self.delete_seen(branch, by, DeleteNote::Held, Some((head, sharing)), None)
    }
    fn delete_seen(
        &self,
        branch: BranchId,
        by: Option<EntityId>,
        note: DeleteNote,
        seen: Option<(&ExpectedHeadToken, &ExpectedSharingToken)>,
        extra: Option<crate::proposal::PublicationWrite>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<DeleteBranchOp>(&self.shared.admission)?;
        let mut branches = vec![branch];
        branches.extend(self.root()?.reference(branch)?.gesture_of);
        self.moved_with(&pass, &branches, |root, limits| {
            deletable(root, branch)?;
            pass.clear(branch, root.protection(branch)?)?;
            let mut records = Records::new(root);
            let (governed, ability) = match &note {
                DeleteNote::Bookmark(name) => {
                    let held = records.bookmark(name)?.filter(|mark| mark.pin() == branch);
                    let taken_on = held.map(|mark| mark.origin());
                    (governing(root, branch, taken_on), Ability::Commit)
                }
                DeleteNote::None | DeleteNote::Name(_) | DeleteNote::Held => {
                    (branch, Ability::Delete)
                }
            };
            self.require_right(root, (governed, by), ability, limits)?;
            // A pin goes only with the bookmark it holds.
            if root.reference(branch)?.pinned && !matches!(note, DeleteNote::Bookmark(_)) {
                return Err(Error::BranchPinned(branch));
            }
            if let Some(seen) = seen {
                require_branch_unmoved(root, branch, seen)?;
            }
            records.delete(note, branch)?;
            let mut writes = records.settled(Vec::new())?;
            if let Some(hook) = &extra {
                writes.extend(hook(root, root.reference(branch)?.head)?);
            }
            let ops = super::git::closing(root, branch, root.reference(branch)?.gesture_of);
            Ok::<_, Error>(RootDelta::transaction(ops, writes))
        })
    }
    /// Refuses a history fork of `from` unless `note` says whose history it is and `by` may
    /// commit to that line. The caller names the line, so it is refused on that name's own
    /// rights first: a principal without them is never told whether `from` belongs to it.
    fn require_line(
        &self,
        root: &DbRoot,
        (from, note): (BranchId, &ForkNote),
        by: Option<EntityId>,
        limits: &mut worth_relational::Validity,
    ) -> Result<(), Error> {
        let line = match note {
            ForkNote::HistoryLine { parent, .. } => governing(root, from, Some(*parent)),
            ForkNote::None | ForkNote::Name(_) | ForkNote::Bookmark(_) => from,
        };
        self.require_right(root, (line, by), Ability::Commit, limits)?;
        match note {
            ForkNote::HistoryLine { parent, .. } => {
                if Records::new(root).line_of(from)? != *parent {
                    self.require_right(root, (from, by), Ability::Commit, limits)?;
                    return Err(Error::Schema("a history line continues another branch"));
                }
                Ok(())
            }
            // It would belong to the pin, whose rights may outlast its line's.
            ForkNote::Bookmark(_) if root.reference(from)?.pinned => Err(Error::BranchPinned(from)),
            ForkNote::Bookmark(_) => Ok(()),
            ForkNote::None if by.is_none() => Ok(()),
            ForkNote::None | ForkNote::Name(_) => Err(Error::Schema(
                "a history fork is recorded as a line or a bookmark",
            )),
        }
    }
    /// Refuses `by`, when a principal is bound, unless it holds `ability` on `branch` as `root`,
    /// the root a movement publishes onto, holds it now.
    pub(super) fn require_right(
        &self,
        root: &DbRoot,
        (branch, by): (BranchId, Option<EntityId>),
        ability: Ability,
        limits: &mut worth_relational::Validity,
    ) -> Result<(), Error> {
        let actor = match by {
            Some(by) => Some(Audience::new(by, branch, self.now()?)),
            None => None,
        };
        limits.branch = actor.map(|audience| (audience, ability));
        require_branch_right(root, &self.shared.schema, actor, ability)
    }
}

/// The protection a line of `from`'s own history is born with.
fn history_protection(root: &DbRoot, from: BranchId) -> Result<BranchProtection, Error> {
    Ok(root
        .protection(from)?
        .without(ProtectionRule::Forbid(BranchOperation::Delete)))
}

/// The home rows a fork opening `branch` at `from`'s head writes: the
/// security plane, `protection` in place of its source's when given, and
/// the records `note` answers, landing with `beside`.
pub(super) fn opening_rows(
    root: &DbRoot,
    (from, branch): (BranchId, BranchId),
    protection: Option<BranchProtection>,
    (note, history): (ForkNote, bool),
    mut beside: Vec<LoggedWrite>,
) -> Result<Vec<LoggedWrite>, Error> {
    beside.extend(fork_plane(&root.home_rows, from, branch)?);
    if let Some(protection) = protection {
        let row = (protection != BranchProtection::open())
            .then(|| BranchSharingRow::of(protection).cell());
        beside.push(LoggedWrite::authored(protection_key(branch), row));
    }
    let mut records = Records::new(root);
    records.fork(note, branch, from, root.head(from)?.id, history)?;
    records.settled(beside)
}

/// [`opening_rows`] for a line of `from`'s own history.
pub(super) fn history_rows(
    root: &DbRoot,
    (from, line): (BranchId, BranchId),
    note: ForkNote,
    beside: Vec<LoggedWrite>,
) -> Result<Vec<LoggedWrite>, Error> {
    let protection = history_protection(root, from)?;
    opening_rows(root, (from, line), Some(protection), (note, true), beside)
}

/// Refuses deleting `branch` when it is main or a gesture is open over it;
/// its protection is the delete pass's own check.
pub(super) fn deletable(root: &DbRoot, branch: BranchId) -> Result<(), Error> {
    if branch == worth_relational::MAIN {
        return Err(Error::MainBranch);
    }
    if let Some(open) = root.reference(branch)?.gesture {
        return Err(Error::GestureActive(open));
    }
    Ok(())
}
impl Home {
    pub fn change_records(&self, change: RecordChange) -> Result<Receipt, Error> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        self.publish_home(&pass, super::lanes::LaneSet::none(), |root, _| {
            let mut records = Records::new(root);
            records.change(change)?;
            let writes = records.settled(Vec::new())?;
            Ok::<_, Error>(
                (!writes.is_empty()).then_some((RootDelta::transaction(Vec::new(), writes), None)),
            )
        })?
        .into_result()
    }
}
