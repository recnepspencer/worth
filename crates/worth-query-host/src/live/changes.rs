//! A live change stream: every program row that changed since the last
//! poll, classified as inserted, updated (with an aspect mask) or removed,
//! disclosed to the principal (S8). Undelivered deltas are bounded in bytes
//! before any is buffered (each written row counts as one change); a stream
//! that falls further behind (or whose branch was rewound under it, or
//! whose principal's authority moved) resets from the head.

use worth_id::CommitId;
use worth_value::Timestamp;

use super::{Frame, LiveCursor};
use crate::home::Fenced;
use crate::lifecycle::FrontDoorOp;
use crate::session::{changes_between, RowChange, Session};
use crate::{Error, Unknown};

/// One principal's change stream over one branch.
pub struct Changes {
    cursor: LiveCursor,
    seen: CommitId,
}

impl<P> Session<P> {
    /// A change stream over the session's branch from its head now.
    pub fn changes(&self) -> Result<Changes, Error> {
        let (branch, reader) = (self.branch()?, self.reader());
        self.core.admit(FrontDoorOp::Subscribe)?;
        let cursor = LiveCursor::open(&self.core, branch, reader)?;
        let seen = self.core.rel.branch(branch)?.head();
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
    /// behind and resumed from the head: re-read what it shows.
    pub fn poll(&mut self) -> Result<Frame<u64, Vec<RowChange>>, Error> {
        let moved = self.cursor.poll()?;
        let (core, branch) = (self.cursor.core().clone(), self.cursor.branch());
        let head = core.rel.branch(branch)?.head();
        if moved.lagged > 0 {
            self.seen = head;
            return Ok(Frame::Reset(moved.lagged));
        }
        if moved.commits == 0 || head == self.seen {
            return Ok(Frame::Quiet);
        }
        // Refused once the reader may no longer enter the branch.
        let opened = core.open_view(branch, self.cursor.reader(), Some(head));
        let Some(Fenced { view, .. }) = Unknown::Commit.absent(opened)? else {
            return Ok(self.resync(head, moved.commits));
        };
        let limit = usize::try_from(core.config.change_bytes).unwrap_or(usize::MAX)
            / std::mem::size_of::<RowChange>();
        let changed = changes_between(&core, &view, self.seen, limit);
        let Some(changes) = Unknown::Commit.absent(changed)?.flatten() else {
            return Ok(self.resync(head, moved.commits));
        };
        self.seen = head;
        Ok(match changes.is_empty() {
            true => Frame::Quiet,
            false => Frame::Delta(changes),
        })
    }

    fn resync(&mut self, head: CommitId, missed: usize) -> Frame<u64, Vec<RowChange>> {
        self.seen = head;
        Frame::Reset(worth_id::usize_to_u64(missed))
    }
}
