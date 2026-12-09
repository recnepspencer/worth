//! The session's view of the history tree: undo, redo with choices, line
//! checkout and bookmarks — each O(1), none discarding a future. Moving a
//! head needs `Write` on the line itself and a branch that admits direct
//! writes; switching to a line needs `Read` on it.

use worth_authz::{Ability, BranchOperation};
use worth_id::BranchId;
use worth_relational::{ForkGrantCeiling, Receipt};

use super::Session;
use crate::diagnostics::TransactionKind;
use crate::history::{self, Bookmark, HistoryLine, HistoryStep};
use crate::journal;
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
        core.admit()?;
        core.require(line, self.session.principal(), Ability::Write)?;
        core.permits(line, BranchOperation::DirectWrite)
    }

    /// Refuses unless the session may stand on `line`.
    fn may_read(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.core;
        core.admit()?;
        core.require(line, self.session.principal(), Ability::Read)
    }

    fn moved(&self, kind: TransactionKind, line: BranchId, receipt: &Receipt) -> Result<(), Error> {
        let actor = (kind, self.session.principal());
        journal::announce(&self.session.core, actor, line, receipt)
    }

    fn truncated(&self, line: BranchId) -> Result<bool, Error> {
        Ok(history::line_of(&self.session.core, line)?.is_some_and(|held| held.truncated()))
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
        history::redo_choices(&self.session.core, self.session.branch()?)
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
        if self.truncated(line)? {
            return Ok(HistoryStep::TruncatedBoundary);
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
        if self.truncated(line)? {
            return Ok(HistoryStep::TruncatedBoundary);
        }
        self.may_read(line)?;
        self.session.move_to(line)?;
        self.at()
    }

    /// Every line of the tree, oldest first.
    pub fn lines(&self) -> Result<Vec<HistoryLine>, Error> {
        history::lines(&self.session.core)
    }

    /// Every bookmark, oldest first.
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>, Error> {
        history::bookmarks(&self.session.core)
    }

    /// Names the session's head `name`, pinning it with a branch of its
    /// own so the bookmark outlives every move of the line.
    pub fn bookmark(&self, name: &str) -> Result<(), Error> {
        let core = &self.session.core;
        let line = self.session.branch()?;
        self.may_move(line)?;
        let _records = core.records.lock()?;
        if history::bookmark(core, name).is_ok() {
            return Err(Error::BranchName { exists: true });
        }
        let reference = core.rel.branch(line)?;
        let pin = core.rel.fork_under(
            line,
            reference.durability(),
            ForkGrantCeiling::inherit_all(),
        )?;
        let mark = Bookmark {
            name: name.to_owned(),
            commit: core.rel.branch(pin)?.head(),
            origin: line,
            pin,
        };
        history::put_bookmark(core, name, Some(&mark))
    }

    pub fn remove_bookmark(&self, name: &str) -> Result<(), Error> {
        let core = &self.session.core;
        let _records = core.records.lock()?;
        let mark = history::bookmark(core, name)?;
        self.may_move(mark.origin)?;
        match core.rel.delete_branch(mark.pin) {
            Ok(_) | Err(worth_relational::Error::UnknownBranch(_)) => {}
            Err(other) => return Err(other.into()),
        }
        history::put_bookmark(core, name, None)
    }

    /// Returns to bookmark `name` in O(1): a new line forks from the
    /// bookmark's pin and the session continues there, so neither the
    /// bookmark nor any line's head moves.
    pub fn goto_bookmark(&self, name: &str) -> Result<HistoryStep, Error> {
        let core = &self.session.core;
        let mark = history::bookmark(core, name)?;
        self.may_read(mark.pin)?;
        let durability = core.rel.branch(mark.pin)?.durability();
        let line = history::fork_line(core, mark.pin, mark.origin, durability)?;
        self.session.move_to(line)?;
        self.at()
    }
}
