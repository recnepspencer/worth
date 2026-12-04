//! Poll the Home's settled commit pulse for changes to the undo cursor.
//!
//! The pulse advances after the write's undo custody has settled. Reading it
//! directly lets the first poll after a commit observe the updated cursor.
use super::{UndoCursor, UndoDenial};
use crate::background::commit_watch::WorthQueryCommittedBasisVersion;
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
/// [`Self::try_recv`].
pub struct UndoWatch<'a> {
    seen: WorthQueryCommittedBasisVersion,
    previous: UndoCursor,
    version: Box<dyn Fn() -> WorthQueryCommittedBasisVersion + 'a>,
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
        let version = (self.version)();
        if self.seen == version {
            return None;
        }
        match (self.cursor)() {
            Ok(cursor) => {
                self.seen = version;
                if cursor == self.previous {
                    return None;
                }
                self.previous = cursor.clone();
                Some(UndoWatchEvent::CursorChanged(cursor))
            }
            Err(UndoDenial::HomeClosed) => Some(self.close()),
            Err(_) => None,
        }
    }
}

impl UndoWatch<'_> {
    fn close(&mut self) -> UndoWatchEvent {
        self.closed = true;
        UndoWatchEvent::Closed
    }
}

pub(super) fn borrowed<'call, P: InstallableProgram>(
    session: &'call WorthQueryHostSession<'_, P::Schema, P>,
) -> Result<UndoWatch<'call>, UndoDenial> {
    let pulse = session
        .home
        .graph_runtime()
        .product_runtime()
        .commit_pulse();
    let seen = WorthQueryCommittedBasisVersion::of(&pulse);
    let previous = session.undo().cursor()?;
    Ok(UndoWatch {
        seen,
        previous,
        version: Box::new(move || WorthQueryCommittedBasisVersion::of(&pulse)),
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
    let seen = session.committed_basis_version();
    let previous = session.undo().cursor()?;
    let reader = session.clone();
    let watched = session.clone();
    let version = session.clone();
    Ok(UndoWatch {
        seen,
        previous,
        version: Box::new(move || version.committed_basis_version()),
        cursor: Box::new(move || reader.undo().cursor()),
        attached: Box::new(move || watched.is_attached()),
        closed: false,
    })
}
