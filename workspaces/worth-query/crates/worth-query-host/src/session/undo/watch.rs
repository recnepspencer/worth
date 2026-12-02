//! Live undo cursor changes over the Home's commit watch.
//!
//! The watch is the Home's own commit watch (`on_commit`): its notifier wakes
//! on every commit, undo and redo of any branch, and a watch only flags the
//! change. The cursor is read when the caller polls, on the caller's thread,
//! so the notifier never holds a session or a Home lock, and a retiring Home
//! is never waited on. Opening a watch needs what reading the cursor needs.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::{UndoCursor, UndoDenial};
use crate::background::commit_watch::WorthQueryCommitWatchGuard;
use crate::program::InstallableProgram;
use crate::session::{WorthQueryHostSession, WorthQueryOwnedSession};

/// One event of an [`UndoWatch`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UndoWatchEvent {
    /// The Home changed since the last event; the cursor as it is now.
    CursorChanged(UndoCursor),
    /// The Home closed; no event follows.
    Closed,
}

/// Cursor changes of one session's branch. Poll it from a UI loop with
/// [`Self::try_recv`]; dropping it unregisters the watch.
pub struct UndoWatch<'a> {
    changed: Arc<AtomicBool>,
    guard: Option<WorthQueryCommitWatchGuard>,
    cursor: Box<dyn Fn() -> Result<UndoCursor, UndoDenial> + 'a>,
    attached: Box<dyn Fn() -> bool + 'a>,
    closed: bool,
}

impl std::fmt::Debug for UndoWatch<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UndoWatch")
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl UndoWatch<'_> {
    /// The next event, without blocking: `None` when nothing changed since the
    /// last one.
    pub fn try_recv(&mut self) -> Option<UndoWatchEvent> {
        if self.closed {
            return None;
        }
        if !(self.attached)() {
            return Some(self.close());
        }
        if !self.changed.swap(false, Ordering::AcqRel) {
            return None;
        }
        match (self.cursor)() {
            Ok(cursor) => Some(UndoWatchEvent::CursorChanged(cursor)),
            Err(UndoDenial::HomeClosed) => Some(self.close()),
            // Read again on the next poll.
            Err(_) => {
                self.changed.store(true, Ordering::Release);
                None
            }
        }
    }
}

impl UndoWatch<'_> {
    fn close(&mut self) -> UndoWatchEvent {
        self.closed = true;
        self.guard = None;
        UndoWatchEvent::Closed
    }
}

fn flag() -> (Arc<AtomicBool>, impl Fn() + Send + Sync + 'static) {
    let changed = Arc::new(AtomicBool::new(false));
    let notified = Arc::clone(&changed);
    (changed, move || notified.store(true, Ordering::Release))
}

pub(super) fn borrowed<'call, P: InstallableProgram>(
    session: &'call WorthQueryHostSession<'_, P::Schema, P>,
) -> Result<UndoWatch<'call>, UndoDenial> {
    session.undo().cursor()?;
    let (changed, notify) = flag();
    let home = session.home;
    let guard = home
        .commit_watch()
        .watch(
            home.holds(),
            home.graph_runtime().commit_pulse(),
            Arc::new(notify),
        )
        .map_err(|_| UndoDenial::HomeClosed)?;
    Ok(UndoWatch {
        changed,
        guard: Some(guard),
        cursor: Box::new(move || session.undo().cursor()),
        attached: Box::new(|| true),
        closed: false,
    })
}

pub(super) fn owned<P>(
    session: &WorthQueryOwnedSession<P::Schema, P>,
) -> Result<UndoWatch<'static>, UndoDenial>
where
    P: InstallableProgram + 'static,
    P::Schema: 'static,
{
    session.undo().cursor()?;
    let (changed, notify) = flag();
    let guard = session
        .on_commit(notify)
        .map_err(|_| UndoDenial::HomeClosed)?;
    let (reader, watched) = (session.clone(), session.clone());
    Ok(UndoWatch {
        changed,
        guard: Some(guard),
        cursor: Box::new(move || reader.undo().cursor()),
        // Closing the Home stops the notifier without a wake.
        attached: Box::new(move || watched.is_attached()),
        closed: false,
    })
}
