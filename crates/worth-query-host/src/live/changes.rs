//! Each delta lists the program rows the principal sees inserted, updated
//! or removed since the last poll. Its byte window covers both the rows
//! and the field identifiers of updates. A stream that falls behind or
//! loses its earlier view resets from the current head.

use std::sync::{Mutex, Weak};

use worth_id::BranchId;
use worth_relational::WatchFootprint;
use worth_value::Timestamp;

use super::{Frame, LiveCursor};
use crate::home::{discloses_alike, Mark, Standing};
use crate::lifecycle::FrontDoorOp;
use crate::session::{changes_between, RowChange, Session};
use crate::{Error, Unknown};

/// One principal's change stream over a branch.
pub struct Changes {
    cursor: LiveCursor,
    seen: Mark,
}

impl<P> Session<P> {
    /// A change stream over the session's branch from its head now; it
    /// follows the session onto any branch it later stands on.
    pub fn changes(&self) -> Result<Changes, Error> {
        self.stream(self.branch()?, self.standing())
    }

    /// A change stream that stays on `branch` wherever the session goes:
    /// [`Session::changes`] as [`Session::pin_branch`] is to
    /// [`Session::pin`]. It stands for what the session's principal and
    /// purpose may observe there, so any session with both may read it.
    pub fn changes_on(&self, branch: BranchId) -> Result<Changes, Error> {
        self.stream(branch, Weak::new())
    }

    fn stream(&self, branch: BranchId, follows: Weak<Mutex<Standing>>) -> Result<Changes, Error> {
        self.core.admit(FrontDoorOp::Subscribe)?;
        let cursor = LiveCursor::open(&self.core, (branch, self.reader()), follows)?;
        let seen = (self.core.open_view(branch, self.reader(), None)?).mark();
        Ok(Changes { cursor, seen })
    }

    /// Calls `wake` whenever what the session's principal may do on
    /// `branch` moves, the branch's deletion included, and for no commit:
    /// for a caller that keeps showing a branch's name. `wake` should only
    /// schedule a re-read. Refused unless the principal may enter it.
    pub fn watch_access(
        &self,
        branch: BranchId,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<AccessWatch, Error> {
        self.core.admit(FrontDoorOp::Subscribe)?;
        let audience = (branch, self.reader());
        let mut cursor = LiveCursor::open(&self.core, audience, Weak::new())?;
        cursor.narrow(WatchFootprint::new())?;
        cursor.on_dirty(wake)?;
        Ok(AccessWatch(cursor))
    }
}

/// Keeps one [`Session::watch_access`] callback subscribed.
pub struct AccessWatch(LiveCursor);

impl AccessWatch {
    /// When the principal's rights on the branch next move with no commit
    /// and no wake: re-read then. Refused once it may not enter the branch.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.0.next_posture_boundary()
    }
}

impl Changes {
    /// Calls `wake` whenever a commit the principal may observe lands on
    /// the branch, or its authority there moves; `wake` should only
    /// schedule a poll.
    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        self.cursor.on_dirty(wake)
    }

    /// When the principal's authority on the branch next moves with no
    /// commit at all (a grant window opening or lapsing): a stream held
    /// idle polls then, and resets.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.cursor.next_posture_boundary()
    }

    /// The rows changed since the last poll (`Delta`), `Quiet` when none
    /// did, or `Reset` with the commits the stream missed when it fell
    /// behind and resumed from the head: re-read what it shows. An undo, a
    /// redo or a switch of the session's branch is a `Delta` of the rows
    /// that differ between the commit last delivered and the head now, each
    /// disclosed as the principal observes it now; a switch to a branch
    /// where other authority decides what it sees resets instead, since
    /// rows both branches hold alike may be disclosed apart.
    pub fn poll(&mut self) -> Result<Frame<u64, Vec<RowChange>>, Error> {
        let moved = self.cursor.poll()?;
        let (core, reader) = (self.cursor.core().clone(), self.cursor.reader());
        let branch = self.cursor.branch();
        if moved.lagged > 0 {
            self.seen = core.open_view(branch, reader, None)?.mark();
            return Ok(Frame::Reset(moved.lagged));
        }
        let head = core.rel.branch(branch)?.head();
        if !moved.any() || (branch, head) == (self.seen.branch, self.seen.commit) {
            return Ok(Frame::Quiet);
        }
        // Refused once the reader may no longer enter the branch.
        let opened = core.open_view(branch, reader, Some(head));
        let Some(fenced) = Unknown::Commit.absent(opened)? else {
            return self.resync(branch, moved.commits);
        };
        let bytes = usize::try_from(core.config.change_bytes).unwrap_or(usize::MAX);
        let Some(from) = core.reopen(self.seen, reader)? else {
            return self.resync(branch, moved.commits);
        };
        if !discloses_alike(&from.view, &fenced.view)? {
            return self.resync(branch, moved.commits);
        }
        let changed = changes_between(&core, &fenced.view, &from.view, bytes);
        let Some(changes) = Unknown::Commit.absent(changed)?.flatten() else {
            return self.resync(branch, moved.commits);
        };
        self.seen = fenced.mark();
        Ok(match changes.is_empty() {
            true => Frame::Quiet,
            false => Frame::Delta(changes),
        })
    }

    fn resync(
        &mut self,
        branch: BranchId,
        missed: usize,
    ) -> Result<Frame<u64, Vec<RowChange>>, Error> {
        let reader = self.cursor.reader();
        self.seen = self.cursor.core().open_view(branch, reader, None)?.mark();
        Ok(Frame::Reset(worth_id::usize_to_u64(missed)))
    }
}
