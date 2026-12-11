//! A live change stream: every program row that changed since the last
//! poll, classified as inserted, updated (with an aspect mask) or removed,
//! disclosed to the principal (S8). Undelivered deltas are bounded in bytes
//! before any is buffered (each written row counts as one change); a stream
//! that falls further behind (or whose branch was rewound under it, or
//! whose principal's authority moved) resets from the head. The stream
//! follows its session: an undo, a redo or a switch of branch delivers
//! the rows that differ between the commit it last delivered and the head
//! the session stands on now, through one structural diff of their trees.

use worth_id::BranchId;
use worth_value::Timestamp;

use super::{Frame, LiveCursor};
use crate::home::{discloses_alike, Mark};
use crate::lifecycle::FrontDoorOp;
use crate::session::{changes_between, RowChange, Session};
use crate::{Error, Unknown};

/// One principal's change stream over the branch its session stands on.
pub struct Changes {
    cursor: LiveCursor,
    seen: Mark,
}

impl<P> Session<P> {
    /// A change stream over the session's branch from its head now; it
    /// follows the session onto any branch it later stands on.
    pub fn changes(&self) -> Result<Changes, Error> {
        let (branch, reader) = (self.branch()?, self.reader());
        self.core.admit(FrontDoorOp::Subscribe)?;
        let cursor = LiveCursor::open(&self.core, (branch, reader), self.standing())?;
        let seen = self.core.open_view(branch, reader, None)?.mark();
        Ok(Changes { cursor, seen })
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
        let limit = usize::try_from(core.config.change_bytes).unwrap_or(usize::MAX)
            / std::mem::size_of::<RowChange>();
        let Some(from) = core.reopen(self.seen, reader)? else {
            return self.resync(branch, moved.commits);
        };
        if !discloses_alike(&from.view, &fenced.view)? {
            return self.resync(branch, moved.commits);
        }
        let changed = changes_between(&core, &fenced.view, &from.view, limit);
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
