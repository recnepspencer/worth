//! The session's view of the history tree: undo, redo with choices, line
//! checkout and bookmarks — without discarding a future. Moving a
//! head needs `Write` on the line itself and a branch that admits direct
//! writes; switching to a line needs `Read` on it. Lines, bookmarks and
//! redo choices list only branches the principal may read, and whether a
//! line was truncated is told only to a principal who may read the line
//! it stands on.

use worth_authz::{Ability, BranchOperation};

use worth_id::BranchId;

use super::Session;

use crate::history::{self, Bookmark, HistoryLine, HistoryStep};
use crate::home::Standing;
use crate::{Error, ExpectedHeadToken, RedoKind, RedoOffer, Unknown};
use worth_home::ForkNote;

/// The session's history-tree operations.
pub struct SessionUndo<'s, P> {
    session: &'s Session<P>,
}

impl<'s, P: worth_query_decl::WorthProgram> SessionUndo<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    fn select(&self, target: Standing) -> Result<HistoryStep, Error> {
        let line = target.branch();
        let home = &self.session.inner.core.rel;
        let head = home.branch(line)?.token(home.home_id());
        self.session.settle(target)?;
        Ok(HistoryStep::Selected { line, head })
    }

    fn source(&self, from: &ExpectedHeadToken) -> Result<(), Error> {
        let branch = self.session.branch()?;
        if from.branch() != branch {
            return Err(Error::HeadMoved { branch });
        }
        Ok(())
    }

    /// Refuses unless the session may move `line`'s head.
    fn may_move(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        core.require(line, self.session.reader(), Ability::Commit)?;
        core.permits(line, BranchOperation::DirectWrite)
    }

    /// Refuses unless the session may stand on `line`.
    fn may_read(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        core.require(line, self.session.reader(), Ability::Enter)
    }

    /// Bookmark `name` if the principal may read its pin; a bookmark
    /// `bookmarks` hides answers as unknown, so its name cannot be probed.
    fn visible_bookmark(&self, name: &str) -> Result<Bookmark, Error> {
        self.session.inner.core.require_open()?;
        let mark = history::bookmark(&self.session.inner.core, name)?;
        match self.session.readable(mark.pin())? {
            true => Ok(mark),
            false => Err(Error::UnknownBookmark),
        }
    }

    /// Refuses unless the session may switch to `line`. A line that is
    /// gone answers [`HistoryStep::TruncatedBoundary`] when it was truncated
    /// and the session may read the line it stands on. Any other line, held
    /// or not, and any line at all when the session may not read its own,
    /// is judged by `line` alone, so an unknown line, a truncated one and
    /// one the session may not enter refuse alike, naming `line`.
    fn reachable(&self, line: BranchId) -> Result<Option<HistoryStep>, Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        let held = Unknown::Branch.absent(core.rel.branch(line).map_err(Error::from))?;
        let shut_out = !self.session.readable(self.session.branch()?)?;
        if held.is_some() || shut_out || !history::truncated(core, line)? {
            return self.may_read(line).map(|()| None);
        }
        Ok(Some(HistoryStep::TruncatedBoundary))
    }

    /// Rewind exactly the group at the observed head, keeping its future.
    pub fn undo(&self, from: &ExpectedHeadToken) -> Result<HistoryStep, Error> {
        self.source(from)?;
        let line = from.branch();
        self.may_move(line)?;
        let receipt = history::undo(&self.session.inner.core, from, self.session.reader())?;
        let head = receipt
            .head()
            .ok_or(worth_relational::Error::Corrupt("undo without head"))?;
        Ok(HistoryStep::Moved {
            line,
            head,
            selected: self.session.branch().ok() == Some(line),
        })
    }

    /// Every visible continuation of the observed head, with both heads
    /// from one root. An unreadable line hides even a change of head.
    pub fn redo_choices(&self, from: &ExpectedHeadToken) -> Result<Vec<RedoOffer>, Error> {
        self.source(from)?;
        let core = &self.session.inner.core;
        core.require_open()?;
        let branch = from.branch();
        if !self.session.readable(branch)? {
            return Ok(Vec::new());
        }
        let futures = core.rel.home_records()?.redo_futures(branch)?;
        if futures.from != *from {
            return Err(Error::HeadMoved { branch });
        }
        history::choices(futures, &|line| self.session.readable(line))
    }

    /// Continue the observed head or ask the caller to choose a future.
    pub fn redo(&self, from: &ExpectedHeadToken) -> Result<HistoryStep, Error> {
        let choices = self.redo_choices(from)?;
        match choices.as_slice() {
            [only] => self.redo_to(only),
            [] => {
                self.may_read(from.branch())?;
                Err(worth_relational::Error::NothingToRedo.into())
            }
            _ => Ok(HistoryStep::ChoiceRequired(choices)),
        }
    }

    /// Continue only the offered pair of lines. A landed redo is final
    /// even if another switch prevents the session from following it.
    pub fn redo_to(&self, offer: &RedoOffer) -> Result<HistoryStep, Error> {
        self.source(offer.from())?;
        let line = offer.line();
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
        let core = &self.session.inner.core;
        let Some(target) = Standing::claim(core, line)? else {
            return Ok(HistoryStep::TruncatedBoundary);
        };
        let from = offer.from().branch();
        self.may_read(from)?;
        match offer.kind() {
            RedoKind::AlreadyAhead => {
                let head = offer.selection(core)?;
                self.session.settle_from(target, Some(from))?;
                Ok(HistoryStep::Selected { line, head })
            }
            RedoKind::NextGroup => {
                self.may_move(line)?;
                let receipt = offer.publish(core, self.session.reader())?;
                let head = receipt
                    .head()
                    .ok_or(worth_relational::Error::Corrupt("redo without head"))?;
                let selected = self.session.settle_from(target, Some(from)).is_ok();
                Ok(HistoryStep::Moved {
                    line,
                    head,
                    selected,
                })
            }
        }
    }

    /// Moves the session onto `line` at its head: O(1), whatever the
    /// distance between the lines, and no head moves.
    pub fn checkout_history(&self, line: BranchId) -> Result<HistoryStep, Error> {
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
        // Retention may have truncated the line since it was found.
        let Some(target) = Standing::claim(&self.session.inner.core, line)? else {
            return Ok(HistoryStep::TruncatedBoundary);
        };
        self.select(target)
    }

    /// Every live line of the tree the principal may read, oldest first.
    pub fn lines(&self) -> Result<Vec<HistoryLine>, Error> {
        self.session.inner.core.require_open()?;
        let mut visible = Vec::new();
        for line in history::lines(&self.session.inner.core)? {
            if self.session.readable(line.line())? {
                visible.push(line);
            }
        }
        Ok(visible)
    }

    /// Every bookmark whose pin the principal may read, oldest first.
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>, Error> {
        self.session.inner.core.require_open()?;
        let mut visible = Vec::new();
        for mark in history::bookmarks(&self.session.inner.core)? {
            if self.session.readable(mark.pin())? {
                visible.push(mark);
            }
        }
        Ok(visible)
    }

    /// Names the session's head `name`, pinning it with a branch of its
    /// own so the bookmark outlives every move of the line.
    pub fn bookmark(&self, name: &str) -> Result<(), Error> {
        let core = &self.session.inner.core;
        let line = self.session.branch()?;
        self.may_move(line)?;
        let durability = core.rel.branch(line)?.durability();
        let plan = history::history_plan(durability, self.session.principal());
        // Checked and taken in the pin's own edit, so two bookmarks racing
        // for one name never both win it.
        core.rel
            .fork(line, plan, ForkNote::Bookmark(name.to_owned()))?;
        Ok(())
    }

    /// The branch whose rights cover `mark`.
    fn governs(&self, mark: &Bookmark) -> Result<BranchId, Error> {
        Ok(self.session.inner.core.rel.home_records()?.governs(mark))
    }

    /// Removes bookmark `name` and the branch pinning it, in one delta.
    pub fn remove_bookmark(&self, name: &str) -> Result<(), Error> {
        let mark = self.visible_bookmark(name)?;
        self.may_move(self.governs(&mark)?)?;
        history::remove_bookmark(&self.session.inner.core, &mark, self.session.principal())
    }

    /// Returns to bookmark `name` in O(1): a new line forks from the
    /// bookmark's pin and the session continues there, so neither the
    /// bookmark nor any line's head moves. Forking requires write access
    /// on the origin, or on its pin if the origin has been removed.
    pub fn goto_bookmark(&self, name: &str) -> Result<HistoryStep, Error> {
        let core = &self.session.inner.core;
        let mark = self.visible_bookmark(name)?;
        self.may_move(self.governs(&mark)?)?;
        let target = history::fork_line(core, &mark, self.session.principal())?;
        self.select(target)
    }
}
