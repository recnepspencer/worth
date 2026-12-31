//! Each delta lists the program rows the principal sees inserted, updated
//! or removed since the last poll. Its byte window covers both the rows
//! and the field identifiers of updates. A stream that falls behind or
//! loses its earlier view resets from the current head.

use worth_id::BranchId;
use worth_value::Timestamp;

use super::cursor::Moved;
use super::{Frame, LiveCursor};
use crate::home::{discloses_alike, Mark};
use crate::read::{changes_between, RowChange};
use crate::session::Session;
use crate::Error;
use worth_query_runtime::Unknown;

/// One principal's change stream over the branch its session stands on.
pub struct Changes {
    pub(crate) cursor: LiveCursor,
    // A page has no disclosed baseline until its first successful evaluation.
    pub(super) seen: Option<Mark>,
}

impl<P> Session<P> {
    /// A change stream over the session's branch from its head now; it
    /// follows the session onto any branch it later stands on.
    #[inline]
    pub fn changes(&self) -> Result<Changes, Error> {
        self.inner.changes()
    }
}

impl crate::session::SessionCore {
    pub(crate) fn changes(&self) -> Result<Changes, Error> {
        let (branch, reader) = (self.branch()?, self.reader());
        self.core.require_open()?;
        let cursor = LiveCursor::open(&self.core, (branch, reader), self.standing())?;
        let seen = self.core.open_view(branch, reader, None)?.mark();
        Ok(Changes {
            cursor,
            seen: Some(seen),
        })
    }
}

impl Changes {
    /// Calls `wake` whenever a commit the principal may observe lands on
    /// the branch, or its authority there moves; `wake` should only
    /// schedule a poll.
    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        self.cursor.rouse(wake)
    }

    /// When the principal's authority on the branch next moves with no
    /// commit at all (a grant window opening or lapsing): a stream held
    /// idle polls then, and resets.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.cursor.earliest_wake(None)
    }

    /// The rows changed since the last poll (`Delta`), `Quiet` when none
    /// did, or `Reset` with the commits the stream missed when it fell
    /// behind and resumed from the head: re-read what it shows. An undo, a
    /// redo or a switch of the session's branch is a `Delta` of the rows
    /// that differ between the commit last delivered and the head now, each
    /// disclosed as the principal observes it now; a switch to a branch
    /// where other authority decides what it sees resets instead, since
    /// rows both branches hold alike may be disclosed apart. A refused poll
    /// keeps what moved, and the next one answers it once, as the refused
    /// one would have.
    pub fn poll(&mut self) -> Result<Frame<u64, Vec<RowChange>>, Error> {
        let owed = self.cursor.poll()?.owed;
        let frame = self.tell(owed)?;
        self.cursor.delivered();
        Ok(frame)
    }

    /// The frame telling everything `moved` since the last one delivered.
    fn tell(&mut self, moved: Moved) -> Result<Frame<u64, Vec<RowChange>>, Error> {
        let (core, reader) = (self.cursor.core().clone(), self.cursor.reader());
        let branch = self.cursor.branch();
        if moved.lagged > 0 {
            self.seen = Some(core.open_view(branch, reader, None)?.mark());
            return Ok(Frame::Reset(moved.lagged));
        }
        let Some(seen) = self.seen else {
            return self.resync(branch, moved.commits);
        };
        let head = core.rel.branch(branch)?.head();
        if !moved.any() || (branch, head) == (seen.branch, seen.commit) {
            return Ok(Frame::Quiet);
        }
        // Refused once the reader may no longer enter the branch. Opened at
        // the head, so a row whose witness has just left is not told.
        let fenced = core.open_view(branch, reader, None)?;
        let bytes = usize::try_from(core.engine_config().delivery_policy().change_window_bytes)
            .unwrap_or(usize::MAX);
        let Some(from) = core.reopen(seen, reader)? else {
            return self.resync(branch, moved.commits);
        };
        if !discloses_alike(&from.view, &fenced.view)? {
            return self.resync(branch, moved.commits);
        }
        let changed = changes_between(&core, &fenced.view, &from.view, bytes);
        let Some(changes) = Unknown::Commit.absent(changed)?.flatten() else {
            return self.resync(branch, moved.commits);
        };
        self.seen = Some(fenced.mark());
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
        self.seen = Some(self.cursor.core().open_view(branch, reader, None)?.mark());
        Ok(Frame::Reset(worth_id::usize_to_u64(missed)))
    }
}
