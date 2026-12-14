//! Branch movements that carry global records in their own root delta: a
//! fork and the records naming it, a deletion and the records forgetting
//! it, land together or not at all, so a crash or a refusal never leaves a
//! branch its records do not describe, or a record naming a branch that is
//! gone. The records are edited against the root the movement publishes
//! onto.

use worth_authz::{Ability, Audience, BranchOperation, BranchProtection, ProtectionRule};
use worth_id::{BranchId, CommitId, EntityId};

use super::publish::Receipt;
use super::record_edit::{at, branch, keys, label, Records, BOOKMARK, INDEX, LABEL, LINE, NAME};
use super::{Home, RecordChange};
use crate::Error;
use worth_relational::require_branch_right;
use worth_relational::DurabilityPolicy;
use worth_relational::{
    admit, DeleteBranchOp, ForkHistoryLineOp, ForkOp, GatePass, GatedOp, WriteRecordsOp,
};
use worth_relational::{fork_plane, protection_key, ForkGrantCeiling};
use worth_relational::{BranchSharingRow, LoggedWrite};
use worth_relational::{DbRoot, RootDelta};
use worth_value::Value;

pub enum ForkNote {
    None,
    Name(String),
    HistoryLine {
        parent: BranchId,
        forked_at: Option<CommitId>,
    },
    Bookmark(String),
}

pub enum DeleteNote {
    None,
    Name(String),
    Bookmark(String),
}

/// The protection a fork is born with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForkProtection {
    /// Its source's protection; refused when the source forbids branching.
    Inherit,
    /// `protection`, whatever its source's; refused when the source forbids
    /// branching.
    Set(BranchProtection),
    /// Durable environment bound to the reader captured at admission.
    Environment(BranchProtection, worth_relational::Reader),
    /// A line of the source's own history: every branch grant and the
    /// source's protection, its governing policy included, except
    /// `forbid_delete` (retention and bookmark removal must be able to
    /// delete it), unclamped. It copies nothing the source does
    /// not already expose to the same principals, so a source that forbids
    /// branching still keeps its own history.
    HistoryLine,
}

/// How one fork is made.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ForkPlan {
    pub durability: DurabilityPolicy,
    pub ceiling: ForkGrantCeiling,
    pub protection: ForkProtection,
    /// The principal forking, who must hold fork on the source as the
    /// root the fork publishes onto holds it; `None` for a fork no
    /// principal makes.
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
    /// Forks a new branch at `from`'s head under `plan` (a bare
    /// durability inherits every branch grant and the source's
    /// protection), writing in the same delta the records `note` answers
    /// for the new branch and the head it forked at. The fork receives its protection and its branch
    /// grants, each allow clamped to the plan's ceiling, in its own delta;
    /// later changes to either branch's grants or protection, and any undo
    /// of either, never reach the other. A history line is its own
    /// lifecycle operation: no protection flag of its source refuses it.
    /// A plan made [`by`](ForkPlan::by) a principal is refused unless it
    /// holds fork on the source as the root the fork publishes onto holds
    /// it, so no revocation slips between a front door's check and the
    /// fork. On an inert source the note can only name this new branch
    /// or register its history entry.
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
            ForkProtection::Inherit | ForkProtection::Set(_) | ForkProtection::Environment(..) => {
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
            if let ForkProtection::Environment(_, reader) = plan.protection {
                if plan.by != Some(reader.principal())
                    || plan.durability != DurabilityPolicy::PowerLossDurable
                {
                    return Err(Error::Schema("environment fork binding"));
                }
                let audience = reader.on(from, self.now()?);
                limits.branch = Some((audience, Ability::Fork));
                require_branch_right(root, &self.shared.schema, Some(audience), Ability::Fork)?;
            } else {
                self.require_right(root, (from, plan.by), Ability::Fork, limits)?;
            }
            let branch = BranchId::new(root.next_branch);
            let ceiling = match plan.protection {
                ForkProtection::HistoryLine => ForkGrantCeiling::inherit_all(),
                ForkProtection::Inherit
                | ForkProtection::Set(_)
                | ForkProtection::Environment(..) => plan.ceiling,
            };
            let protection = match plan.protection {
                ForkProtection::Inherit => None,
                ForkProtection::Set(protection) | ForkProtection::Environment(protection, _) => {
                    self.admit_protection(protection)?;
                    Some(protection)
                }
                ForkProtection::HistoryLine => Some(history_protection(root, from)?),
            };
            let pinned = matches!(note, ForkNote::Bookmark(_));
            let history = plan.protection == ForkProtection::HistoryLine && plan.by.is_none();
            let home = opening_rows(
                root,
                (from, branch),
                protection,
                (note, history),
                Vec::new(),
            )?;
            let delta = RootDelta::Fork {
                branch,
                from,
                durability: plan.durability,
                gesture_of: None,
                pinned,
                ceiling: ceiling.masks(),
                home,
            };
            Ok((delta, branch))
        })
    }

    /// Deletes `branch`, writing the records `note` edits in the same
    /// delta. Bound to a principal by `by`, it is refused unless that
    /// principal holds delete on the branch as the root the deletion
    /// publishes onto holds it. Notes may only retire this branch's name
    /// or its bookmark and the matching index; a bookmark's pin is deleted
    /// only with its bookmark. A history line is retired
    /// by [`Home::retire_history_line`] instead.
    pub fn delete_branch(
        &self,
        branch: BranchId,
        by: Option<EntityId>,
        note: DeleteNote,
    ) -> Result<Receipt, Error> {
        let pass = admit::<DeleteBranchOp>(&self.shared.admission)?;
        let mut branches = vec![branch];
        branches.extend(self.root()?.reference(branch)?.gesture_of);
        self.moved_with(&pass, &branches, |root, limits| {
            deletable(root, branch)?;
            pass.clear(branch, root.protection(branch)?)?;
            self.require_right(root, (branch, by), Ability::Delete, limits)?;
            // A pin goes only with the bookmark it holds.
            if root.reference(branch)?.pinned && !matches!(note, DeleteNote::Bookmark(_)) {
                return Err(Error::BranchPinned(branch));
            }
            let mut records = Records::new(root);
            records.delete(note, branch, by.is_none())?;
            Ok::<_, Error>(RootDelta::Delete {
                branch,
                home: records.settled(Vec::new())?,
            })
        })
    }

    /// Refuses `by`, when a principal is bound, unless it holds `ability`
    /// on `branch` as `root`, the root a movement publishes onto, holds it
    /// now.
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
fn opening_rows(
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

impl Records<'_> {
    pub(super) fn fork(
        &mut self,
        note: ForkNote,
        id: BranchId,
        from: BranchId,
        head: CommitId,
        history: bool,
    ) -> Result<(), Error> {
        let key = id.get().to_le_bytes();
        match note {
            ForkNote::None => Ok(()),
            ForkNote::Name(name) => {
                if self.get(NAME, name.as_bytes())?.is_some() {
                    return Err(Error::NameTaken);
                }
                self.write(NAME, name.as_bytes(), Some(vec![Value::UInt(id.get())]))?;
                self.write(LABEL, &key, Some(vec![Value::Text(name.into())]))
            }
            ForkNote::HistoryLine { parent, forked_at } if history => self.indexed(
                LINE,
                &key,
                Some(vec![
                    Value::UInt(parent.get()),
                    at(forked_at.unwrap_or(head)),
                ]),
            ),
            ForkNote::Bookmark(name) if history => {
                if self.get(BOOKMARK, name.as_bytes())?.is_some() {
                    return Err(Error::NameTaken);
                }
                self.indexed(
                    BOOKMARK,
                    name.as_bytes(),
                    Some(vec![
                        at(head),
                        Value::UInt(from.get()),
                        Value::UInt(id.get()),
                    ]),
                )
            }
            ForkNote::HistoryLine { .. } | ForkNote::Bookmark(_) => {
                Err(Error::Schema("history note requires a history fork"))
            }
        }
    }

    pub(super) fn delete(
        &mut self,
        note: DeleteNote,
        id: BranchId,
        history: bool,
    ) -> Result<(), Error> {
        let key = id.get().to_le_bytes();
        let refused = Error::Schema("deletion note does not match the branch");
        match note {
            DeleteNote::None => self.discard(id),
            DeleteNote::Name(name) => {
                if self
                    .get(NAME, name.as_bytes())?
                    .as_deref()
                    .map(branch)
                    .transpose()?
                    != Some(id)
                    || self.get(LABEL, &key)?.as_deref().map(label).transpose()?
                        != Some(name.as_str())
                {
                    return Err(refused);
                }
                self.write(NAME, name.as_bytes(), None)?;
                self.write(LABEL, &key, None)
            }
            DeleteNote::Bookmark(name) if history && self.unpin(&name, id)? => Ok(()),
            DeleteNote::Bookmark(_) => Err(refused),
        }
    }

    pub(super) fn discard(&mut self, id: BranchId) -> Result<(), Error> {
        if let Some(row) = self.get(LABEL, &id.get().to_le_bytes())? {
            self.delete(DeleteNote::Name(label(&row)?.to_owned()), id, true)?;
        }
        self.forget_line(id, false)?;
        for key in keys(self.get(BOOKMARK, INDEX)?)? {
            let name =
                std::str::from_utf8(key.as_bytes()).map_err(|_| Error::Corrupt("bookmark name"))?;
            self.unpin(name, id)?;
        }
        Ok(())
    }
}

impl Home {
    pub fn change_records(&self, change: RecordChange) -> Result<Receipt, Error> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        self.publish_home(&pass, super::lanes::LaneSet::none(), |root, _| {
            let mut records = Records::new(root);
            records.change(root, change)?;
            let writes = records.settled(Vec::new())?;
            Ok::<_, Error>((!writes.is_empty()).then_some({
                (
                    RootDelta::Home {
                        writes,
                        effects: Vec::new(),
                    },
                    None,
                )
            }))
        })?
        .into_result()
    }
}
