//! The session's view of the history tree: undo, redo with choices, line
//! checkout and bookmarks — each O(1), none discarding a future. Moving a
//! head needs `Write` on the line itself and a branch that admits direct
//! writes; switching to a line needs `Read` on it. Lines, bookmarks and
//! redo choices list only branches the principal may read, and whether a
//! line was truncated is told only to a principal who may read the line
//! it stands on.

use worth_authz::{Ability, BranchOperation};
use worth_id::BranchId;
use worth_relational::Receipt;

use super::Session;
use crate::diagnostics::TransactionKind;
use crate::history::{self, Bookmark, HistoryLine, HistoryStep};
use crate::home::RecordTxn;
use crate::journal;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// The session's history-tree operations.
pub struct SessionUndo<'s, P> {
    session: &'s Session<P>,
}

impl<'s, P> SessionUndo<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    fn at(&self) -> Result<HistoryStep, Error> {
        let line = self.session.branch()?;
        Ok(HistoryStep::At {
            line,
            head: self.session.core.rel.branch(line)?.head(),
        })
    }

    /// Refuses unless the session may move `line`'s head.
    fn may_move(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::History)?;
        core.require(line, self.session.principal(), Ability::Write)?;
        core.permits(line, BranchOperation::DirectWrite)
    }

    /// Refuses unless the session may stand on `line`.
    fn may_read(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::History)?;
        core.require(line, self.session.principal(), Ability::Read)
    }

    /// Bookmark `name` if the principal may read its pin; a bookmark
    /// `bookmarks` hides answers as unknown, so its name cannot be probed.
    fn visible_bookmark(&self, name: &str) -> Result<Bookmark, Error> {
        self.session.core.admit(FrontDoorOp::History)?;
        let mark = history::bookmark(&self.session.core, name)?;
        match self.session.readable(mark.pin)? {
            true => Ok(mark),
            false => Err(Error::UnknownBookmark),
        }
    }

    fn moved(&self, kind: TransactionKind, line: BranchId, receipt: &Receipt) -> Result<(), Error> {
        let actor = (kind, self.session.principal());
        journal::announce(&self.session.core, actor, line, receipt)
    }

    /// Refuses unless the session may switch to `line`. A line that is
    /// gone answers [`HistoryStep::TruncatedBoundary`] when it was truncated
    /// and the session may read the line it stands on.
    fn reachable(&self, line: BranchId) -> Result<Option<HistoryStep>, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::History)?;
        match core.rel.branch(line) {
            Ok(_) => self.may_read(line).map(|()| None),
            Err(worth_relational::Error::UnknownBranch(_)) => {
                self.may_read(self.session.branch()?)?;
                match history::truncated(core, line)? {
                    true => Ok(Some(HistoryStep::TruncatedBoundary)),
                    false => Err(worth_relational::Error::UnknownBranch(line).into()),
                }
            }
            Err(other) => Err(other.into()),
        }
    }

    /// Undoes the newest undo group on the session's line. Its future is
    /// kept: a later edit on the line ends only the in-place redo.
    pub fn undo(&self) -> Result<HistoryStep, Error> {
        let line = self.session.branch()?;
        self.may_move(line)?;
        let receipt = history::undo(&self.session.core, line)?;
        self.moved(TransactionKind::Undo, line, &receipt)?;
        self.at()
    }

    /// Every line whose next step continues from the session's head.
    pub fn redo_choices(&self) -> Result<Vec<BranchId>, Error> {
        self.session.core.admit(FrontDoorOp::History)?;
        let visible = |branch| self.session.readable(branch);
        history::redo_choices(&self.session.core, self.session.branch()?, &visible)
    }

    /// Redoes the one future of the head, or asks for a choice.
    pub fn redo(&self) -> Result<HistoryStep, Error> {
        match self.redo_choices()?.as_slice() {
            [only] => self.redo_to(*only),
            [] => Err(worth_relational::Error::NothingToRedo.into()),
            many => Ok(HistoryStep::ChoiceRequired(many.to_vec())),
        }
    }

    /// Continues along `line`: redoes one group in place when it is the
    /// session's line; otherwise switches to it, and redoes its next group
    /// when it waits at the same head. O(1) either way.
    pub fn redo_to(&self, line: BranchId) -> Result<HistoryStep, Error> {
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
        let core = &self.session.core;
        let head = core.rel.branch(self.session.branch()?)?.head();
        let reference = core.rel.branch(line)?;
        if reference.head() == head && reference.redo_tip().is_some() {
            self.may_move(line)?;
            self.session.move_to(line)?;
            let receipt = core.rel.redo(line)?;
            self.moved(TransactionKind::Redo, line, &receipt)?;
        } else {
            self.may_read(line)?;
            self.session.move_to(line)?;
        }
        self.at()
    }

    /// Moves the session onto `line` at its head: O(1), whatever the
    /// distance between the lines, and no head moves.
    pub fn checkout_history(&self, line: BranchId) -> Result<HistoryStep, Error> {
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
        self.session.move_to(line)?;
        self.at()
    }

    /// Every live line of the tree the principal may read, oldest first.
    pub fn lines(&self) -> Result<Vec<HistoryLine>, Error> {
        self.session.core.admit(FrontDoorOp::History)?;
        let mut visible = Vec::new();
        for line in history::lines(&self.session.core)? {
            if self.session.readable(line.line())? {
                visible.push(line);
            }
        }
        Ok(visible)
    }

    /// Every bookmark whose pin the principal may read, oldest first.
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>, Error> {
        self.session.core.admit(FrontDoorOp::History)?;
        let mut visible = Vec::new();
        for mark in history::bookmarks(&self.session.core)? {
            if self.session.readable(mark.pin)? {
                visible.push(mark);
            }
        }
        Ok(visible)
    }

    /// Names the session's head `name`, pinning it with a branch of its
    /// own so the bookmark outlives every move of the line.
    pub fn bookmark(&self, name: &str) -> Result<(), Error> {
        let core = &self.session.core;
        let line = self.session.branch()?;
        self.may_move(line)?;
        let durability = core.rel.branch(line)?.durability();
        let plan = history::history_plan(durability);
        // Checked and taken in the pin's own edit, so two bookmarks racing
        // for one name never both win it.
        core.rel.fork(line, plan, |edit, pin, commit| {
            let mut records = RecordTxn::new(edit);
            if records.get::<Bookmark>(name.as_bytes())?.is_some() {
                return Err(Error::BranchName { exists: true });
            }
            records.put(&Bookmark {
                name: name.to_owned(),
                commit,
                origin: line,
                pin,
            })
        })?;
        Ok(())
    }

    /// Removes bookmark `name` and the branch pinning it, in one delta.
    pub fn remove_bookmark(&self, name: &str) -> Result<(), Error> {
        let core = &self.session.core;
        let mark = self.visible_bookmark(name)?;
        self.may_move(mark.origin)?;
        let removed = |records: &mut RecordTxn<'_, '_>| records.remove::<Bookmark>(name.as_bytes());
        match core
            .rel
            .delete_branch(mark.pin, |edit| removed(&mut RecordTxn::new(edit)))
        {
            Ok(_) => Ok(()),
            Err(Error::Relational(refused))
                if matches!(*refused, worth_relational::Error::UnknownBranch(_)) =>
            {
                core.records().edit(removed)
            }
            Err(other) => Err(other),
        }
    }

    /// Returns to bookmark `name` in O(1): a new line forks from the
    /// bookmark's pin and the session continues there, so neither the
    /// bookmark nor any line's head moves.
    pub fn goto_bookmark(&self, name: &str) -> Result<HistoryStep, Error> {
        let core = &self.session.core;
        let mark = self.visible_bookmark(name)?;
        let durability = core.rel.branch(mark.pin)?.durability();
        let line = history::fork_line(core, mark.pin, mark.origin, durability)?;
        self.session.move_to(line)?;
        self.at()
    }
}
