//! The session's view of the history tree: undo, redo with choices, line
//! checkout and bookmarks — each O(1), none discarding a future. Moving a
//! head needs `Write` on the line itself and a branch that admits direct
//! writes; switching to a line needs `Read` on it. Lines, bookmarks and
//! redo choices list only branches the principal may read, and whether a
//! line was truncated is told only to a principal who may read the line
//! it stands on.

use worth_authz::{Ability, BranchOperation};
use worth_home::Receipt;
use worth_id::BranchId;

use super::Session;
use crate::diagnostics::TransactionKind;
use crate::history::{self, Bookmark, HistoryLine, HistoryStep};
use crate::home::Standing;
use crate::lifecycle::FrontDoorOp;
use crate::{Error, Unknown};
use worth_home::ForkNote;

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
        core.require(
            line,
            crate::write::writer(self.session.reader()),
            Ability::Commit,
        )?;
        core.permits(line, BranchOperation::DirectWrite)
    }

    /// Refuses unless the session may stand on `line`.
    fn may_read(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::History)?;
        core.require(line, self.session.reader(), Ability::Enter)
    }

    /// Bookmark `name` if the principal may read its pin; a bookmark
    /// `bookmarks` hides answers as unknown, so its name cannot be probed.
    fn visible_bookmark(&self, name: &str) -> Result<Bookmark, Error> {
        self.session.core.admit(FrontDoorOp::History)?;
        let mark = history::bookmark(&self.session.core, name)?;
        match self.session.readable(mark.pin())? {
            true => Ok(mark),
            false => Err(Error::UnknownBookmark),
        }
    }

    fn moved(&self, kind: TransactionKind, line: BranchId, receipt: &Receipt) {
        let actor = (kind, self.session.principal());
        self.session.core.announce(actor, line, receipt)
    }

    /// Refuses unless the session may switch to `line`. A line that is
    /// gone answers [`HistoryStep::TruncatedBoundary`] when it was truncated
    /// and the session may read the line it stands on. Any other line, held
    /// or not, and any line at all when the session may not read its own,
    /// is judged by `line` alone, so an unknown line, a truncated one and
    /// one the session may not enter refuse alike, naming `line`.
    fn reachable(&self, line: BranchId) -> Result<Option<HistoryStep>, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::History)?;
        let held = Unknown::Branch.absent(core.rel.branch(line).map_err(Error::from))?;
        let shut_out = !self.session.readable(self.session.branch()?)?;
        if held.is_some() || shut_out || !history::truncated(core, line)? {
            return self.may_read(line).map(|()| None);
        }
        Ok(Some(HistoryStep::TruncatedBoundary))
    }

    /// Undoes the newest undo group on the session's line. Its future is
    /// kept: a later edit on the line ends only the in-place redo.
    pub fn undo(&self) -> Result<HistoryStep, Error> {
        let line = self.session.branch()?;
        self.may_move(line)?;
        let receipt = history::undo(&self.session.core, line, self.session.principal())?;
        self.moved(TransactionKind::Undo, line, &receipt);
        let head = receipt
            .commit()
            .ok_or(worth_relational::Error::Corrupt("undo without head"))?;
        Ok(HistoryStep::At { line, head })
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
        // Keep both lines occupied until the redo has landed.
        let Some(target) = Standing::claim(core, line)? else {
            return Ok(HistoryStep::TruncatedBoundary);
        };
        let head = core.rel.branch(self.session.branch()?)?.head();
        let reference = core.rel.branch(line)?;
        if reference.head() == head && reference.redo_tip().is_some() {
            self.may_move(line)?;
            let receipt = core.rel.redo(line, Some(self.session.principal()))?;
            self.session.settle(target)?;
            self.moved(TransactionKind::Redo, line, &receipt);
        } else {
            self.may_read(line)?;
            self.session.settle(target)?;
        }
        self.at()
    }

    /// Moves the session onto `line` at its head: O(1), whatever the
    /// distance between the lines, and no head moves.
    pub fn checkout_history(&self, line: BranchId) -> Result<HistoryStep, Error> {
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
        // Retention may have truncated the line since it was found.
        let Some(target) = Standing::claim(&self.session.core, line)? else {
            return Ok(HistoryStep::TruncatedBoundary);
        };
        self.session.settle(target)?;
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
            if self.session.readable(mark.pin())? {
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
        core.rel
            .fork(line, plan, ForkNote::Bookmark(name.to_owned()))?;
        Ok(())
    }

    /// A pin keeps the origin's inherited grants after the line is gone.
    fn governs(&self, mark: &Bookmark) -> Result<BranchId, Error> {
        let origin = self
            .session
            .core
            .rel
            .branch(mark.origin())
            .map_err(Error::from);
        Ok(if Unknown::Branch.absent(origin)?.is_some() {
            mark.origin()
        } else {
            mark.pin()
        })
    }

    /// Removes bookmark `name` and the branch pinning it, in one delta.
    pub fn remove_bookmark(&self, name: &str) -> Result<(), Error> {
        let mark = self.visible_bookmark(name)?;
        self.may_move(self.governs(&mark)?)?;
        history::remove_bookmark(&self.session.core, &mark)
    }

    /// Returns to bookmark `name` in O(1): a new line forks from the
    /// bookmark's pin and the session continues there, so neither the
    /// bookmark nor any line's head moves. Forking requires write access
    /// on the origin, or on its pin if the origin has been removed.
    pub fn goto_bookmark(&self, name: &str) -> Result<HistoryStep, Error> {
        let core = &self.session.core;
        let mark = self.visible_bookmark(name)?;
        self.may_move(self.governs(&mark)?)?;
        let durability = core.rel.branch(mark.pin())?.durability();
        let target = history::fork_line(core, mark.pin(), mark.origin(), durability)?;
        self.session.settle(target)?;
        self.at()
    }
}
