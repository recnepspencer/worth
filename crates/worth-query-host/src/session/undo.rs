//! History sub-handle for undo, redo, line checkout and bookmarks — without
//! discarding a future.

use worth_authz::{Ability, BranchOperation};
use worth_home::ForkNote;
use worth_id::BranchId;
use worth_query_runtime::Unknown;
use worth_relational::BranchHead;

use super::Session;
use crate::history::{self, Bookmark, BookmarkOp, HistoryLine, HistoryStep};
use crate::home::Standing;
use crate::Error;

/// The session's history tree handle: undo, redo, line checkout, and bookmarks.
pub struct SessionHistory<'s, P: worth_query_decl::lowering::ProgramScope> {
    session: &'s Session<P>,
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// Access undo, redo, history lines and bookmarks for this session.
    #[inline]
    pub fn history(&self) -> SessionHistory<'_, P> {
        SessionHistory { session: self }
    }
}

impl<P: worth_query_decl::lowering::ProgramScope> SessionHistory<'_, P> {
    /// Page through the reader's disclosed commit history.
    pub fn commit_log(
        &self,
        after: Option<worth_id::CommitId>,
        limit: usize,
    ) -> Result<crate::CommitLogPage, Error> {
        worth_query_runtime::session_history_page(
            &self.session.inner.core,
            self.session.current_branch()?,
            self.session.reader(),
            after,
            limit,
        )
    }
    /// Follow a disclosed parent without changing the session's standing.
    pub fn commit_info(
        &self,
        commit: worth_id::CommitId,
    ) -> Result<Option<crate::CommitRecord>, Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        let Some(pin) = core.try_open_view(
            self.session.current_branch()?,
            self.session.reader(),
            Some(commit),
        )?
        else {
            return Ok(None);
        };
        core.release_through(&pin.view, || {
            Ok(pin.view.commit_meta()?.map(crate::CommitRecord::of))
        })
    }
}
impl<P: worth_query_decl::WorthProgram> SessionHistory<'_, P> {
    fn select(&self, target: Standing) -> Result<HistoryStep, Error> {
        let line = target.branch();
        let home = &self.session.inner.core.rel;
        let head = home.branch(line)?.token(home.home_id());
        self.session.settle(target)?;
        Ok(HistoryStep::Selected { line, head })
    }

    fn source(&self, from: &BranchHead) -> Result<(), Error> {
        let branch = self.session.current_branch()?;
        if from.branch() != branch {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::HeadMoved {
                    branch,
                    heads: None,
                },
            ));
        }
        Ok(())
    }

    fn may_move(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        core.require(line, self.session.reader(), Ability::Commit)?;
        core.permits(line, BranchOperation::DirectWrite)
    }

    fn may_read(&self, line: BranchId) -> Result<(), Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        core.require(line, self.session.reader(), Ability::Enter)
    }

    fn visible_bookmark(&self, name: &str) -> Result<Bookmark, Error> {
        self.session.inner.core.require_open()?;
        let mark = history::bookmark(&self.session.inner.core, name)?;
        match self.session.readable(mark.pin())? {
            true => Ok(mark),
            false => Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::UnknownBookmark,
            )),
        }
    }

    fn reachable(&self, line: BranchId) -> Result<Option<HistoryStep>, Error> {
        let core = &self.session.inner.core;
        core.require_open()?;
        let held = Unknown::Branch.absent(core.rel.branch(line).map_err(Error::from))?;
        let shut_out = !self.session.readable(self.session.current_branch()?)?;
        if held.is_some() || shut_out || !history::truncated(core, line)? {
            return self.may_read(line).map(|()| None);
        }
        Ok(Some(HistoryStep::TruncatedBoundary))
    }

    /// Rewind exactly the group at the observed head, keeping its future.
    pub fn undo(&self, from: &BranchHead) -> Result<HistoryStep, Error> {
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
            selected: self.session.current_branch().ok() == Some(line),
        })
    }

    fn visible_futures(&self, from: &BranchHead) -> Result<Vec<BranchHead>, Error> {
        self.source(from)?;
        let core = &self.session.inner.core;
        core.require_open()?;
        let branch = from.branch();
        if !self.session.readable(branch)? {
            return Ok(Vec::new());
        }
        let futures = core.rel.home_records()?.redo_futures(branch)?;
        if futures.from != *from {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::HeadMoved {
                    branch,
                    heads: None,
                },
            ));
        }
        let mut visible = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (to, future) in futures.candidates {
            if !seen.contains(&future) && self.session.readable(to.branch())? {
                seen.insert(future);
                visible.push(to);
            }
        }
        Ok(visible)
    }

    fn apply_future(&self, from: &BranchHead, to: &BranchHead) -> Result<HistoryStep, Error> {
        let line = to.branch();
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
        let core = &self.session.inner.core;
        let Some(target) = Standing::claim(core, line)? else {
            return Ok(HistoryStep::TruncatedBoundary);
        };
        self.may_read(from.branch())?;
        self.apply_claimed_future(from, to, target)
    }

    fn apply_claimed_future(
        &self,
        from: &BranchHead,
        to: &BranchHead,
        target: Standing,
    ) -> Result<HistoryStep, Error> {
        let line = to.branch();
        let core = &self.session.inner.core;
        if from.head() != to.head() {
            let futures = core.rel.home_records()?.redo_futures(from.branch())?;
            if futures.from != *from {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::HeadMoved {
                        branch: from.branch(),
                        heads: None,
                    },
                ));
            }
            if !futures.candidates.iter().any(|(cand, _)| cand == to) {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::HeadMoved {
                        branch: line,
                        heads: None,
                    },
                ));
            }
            self.session.settle_from(target, Some(from.branch()))?;
            Ok(HistoryStep::Selected { line, head: *to })
        } else {
            self.may_move(line)?;
            let receipt = history::redo(core, from, to, self.session.reader())?;
            let head = receipt
                .head()
                .ok_or(worth_relational::Error::Corrupt("redo without head"))?;
            let selected = self
                .session
                .settle_from(target, Some(from.branch()))
                .is_ok();
            Ok(HistoryStep::Moved {
                line,
                head,
                selected,
            })
        }
    }

    /// Visible redo lines branching from `from`, without moving any head.
    pub fn futures(&self, from: &BranchHead) -> Result<Vec<BranchId>, Error> {
        let choices = self.visible_futures(from)?;
        Ok(choices.iter().map(BranchHead::branch).collect())
    }

    /// Continue the observed head, or return `HistoryStep::ChoiceRequired(lines)`
    /// when multiple undone futures branch from `from`.
    pub fn redo(&self, from: &BranchHead) -> Result<HistoryStep, Error> {
        let choices = self.visible_futures(from)?;
        match choices.as_slice() {
            [only] => self.apply_future(from, only),
            [] => {
                self.may_read(from.branch())?;
                Err(worth_relational::Error::NothingToRedo.into())
            }
            many => Ok(HistoryStep::ChoiceRequired(
                many.iter().map(BranchHead::branch).collect(),
            )),
        }
    }

    /// Continue along a chosen redo `line` returned by `HistoryStep::ChoiceRequired`.
    pub fn redo_line(&self, from: &BranchHead, line: BranchId) -> Result<HistoryStep, Error> {
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
        let core = &self.session.inner.core;
        let Some(target) = Standing::claim(core, line)? else {
            return Ok(HistoryStep::TruncatedBoundary);
        };
        self.may_read(from.branch())?;
        let choices = self.visible_futures(from)?;
        let chosen = choices
            .iter()
            .find(|c| c.branch() == line)
            .ok_or(worth_relational::Error::NothingToRedo)?;
        self.apply_claimed_future(from, chosen, target)
    }

    /// Moves the session onto `line` at its head in O(1), without moving any head.
    pub fn checkout(&self, line: BranchId) -> Result<HistoryStep, Error> {
        if let Some(boundary) = self.reachable(line)? {
            return Ok(boundary);
        }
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

    fn governs(&self, mark: &Bookmark) -> Result<BranchId, Error> {
        Ok(self.session.inner.core.rel.home_records()?.governs(mark))
    }

    /// Create, jump to, or remove a named history bookmark.
    pub fn bookmark(&self, op: BookmarkOp<'_>) -> Result<Option<HistoryStep>, Error> {
        let core = &self.session.inner.core;
        match op {
            BookmarkOp::Create(name) => {
                let line = self.session.current_branch()?;
                self.may_move(line)?;
                let durability = core.rel.branch(line)?.durability();
                let plan = history::history_plan(durability, self.session.principal());
                core.rel
                    .fork(line, plan, ForkNote::Bookmark(name.to_owned()))?;
                Ok(None)
            }
            BookmarkOp::Goto(name) => {
                let mark = self.visible_bookmark(name)?;
                self.may_move(self.governs(&mark)?)?;
                let target = history::fork_line(core, &mark, self.session.principal())?;
                Ok(Some(self.select(target)?))
            }
            BookmarkOp::Remove(name) => {
                let mark = self.visible_bookmark(name)?;
                self.may_move(self.governs(&mark)?)?;
                history::remove_bookmark(core, &mark, self.session.principal())?;
                Ok(None)
            }
        }
    }
}
