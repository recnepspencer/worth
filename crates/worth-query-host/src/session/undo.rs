//! The session's view of the history tree: undo, redo with choices,
//! O(1) line checkout and bookmarks.

use worth_id::BranchId;
use worth_relational::Receipt;

use super::Session;
use crate::diagnostics::{TransactionEvent, TransactionKind};
use crate::history::{self, HistoryLine, HistoryStep};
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

    fn publish(&self, kind: TransactionKind, receipt: &Receipt) -> Result<(), Error> {
        let event = TransactionEvent {
            kind,
            branch: self.session.branch()?,
            commit: receipt.commit(),
            actor: Some(self.session.principal()),
            lsn: receipt.lsn(),
        };
        self.session.core.transactions.lock()?.publish(event);
        Ok(())
    }

    fn truncated(&self, line: BranchId) -> Result<bool, Error> {
        Ok(history::line_of(&self.session.core, line)?.is_some_and(|held| held.truncated()))
    }

    /// Undoes the newest undo group on the session's line.
    pub fn undo(&self) -> Result<HistoryStep, Error> {
        let receipt = self.session.core.rel.undo(self.session.branch()?)?;
        self.publish(TransactionKind::Undo, &receipt)?;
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

    /// Continues along `line`: switches to it, and redoes its next step
    /// when it continues from the same head.
    pub fn redo_to(&self, line: BranchId) -> Result<HistoryStep, Error> {
        if self.truncated(line)? {
            return Ok(HistoryStep::TruncatedBoundary);
        }
        let core = &self.session.core;
        let head = core.rel.branch(self.session.branch()?)?.head();
        let reference = core.rel.branch(line)?;
        self.session.move_to(line)?;
        if reference.head() == head && reference.redo_tip().is_some() {
            let receipt = core.rel.redo(line)?;
            self.publish(TransactionKind::Redo, &receipt)?;
        }
        self.at()
    }

    /// Moves the session onto `line` at its head: O(1), whatever the
    /// distance between the lines.
    pub fn checkout_history(&self, line: BranchId) -> Result<HistoryStep, Error> {
        if self.truncated(line)? {
            return Ok(HistoryStep::TruncatedBoundary);
        }
        self.session.core.rel.branch(line)?;
        self.session.move_to(line)?;
        self.at()
    }

    /// Every line of the tree, oldest first.
    pub fn lines(&self) -> Result<Vec<HistoryLine>, Error> {
        history::lines(&self.session.core)
    }

    /// Names the session's line and head `name`.
    pub fn bookmark(&self, name: &str) -> Result<(), Error> {
        let line = self.session.branch()?;
        let head = self.session.core.rel.branch(line)?.head();
        history::put_bookmark(&self.session.core, name, Some((line, head)))
    }

    pub fn remove_bookmark(&self, name: &str) -> Result<(), Error> {
        history::bookmark(&self.session.core, name)?;
        history::put_bookmark(&self.session.core, name, None)
    }

    /// Returns to bookmark `name`: switches to its line, then steps along
    /// it (O(distance)) until the head is the bookmarked commit.
    pub fn goto_bookmark(&self, name: &str) -> Result<HistoryStep, Error> {
        let (line, commit) = history::bookmark(&self.session.core, name)?;
        if let HistoryStep::TruncatedBoundary = self.checkout_history(line)? {
            return Ok(HistoryStep::TruncatedBoundary);
        }
        match history::walk_to(&self.session.core, line, commit)? {
            true => self.at(),
            false => Ok(HistoryStep::TruncatedBoundary),
        }
    }
}
