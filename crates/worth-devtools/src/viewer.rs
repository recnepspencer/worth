//! Whom a view was disclosed to, and how it is told it is out of date.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_query_host::{BranchId, EntityId, PurposeId, Session};

use crate::error::Error;

/// Everything that decides what a session may see: two sessions with the
/// same viewer are shown the same, and nothing shown to one viewer may be
/// shown to another.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Viewer {
    pub(crate) principal: EntityId,
    pub(crate) purpose: Option<PurposeId>,
    pub(crate) branch: BranchId,
}

impl Viewer {
    pub(crate) fn of<P>(session: &Session<P>) -> Result<Self, Error> {
        Ok(Self {
            principal: session.principal(),
            purpose: session.purpose(),
            branch: session.branch()?,
        })
    }
}

/// Marks one followed view out of date and wakes the application.
pub(crate) struct Bell {
    dirty: AtomicBool,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Bell {
    /// A bell that has rung: nothing has been read yet.
    pub(crate) fn rung(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            dirty: AtomicBool::new(true),
            wake,
        }
    }

    pub(crate) fn ring(&self) {
        self.mark();
        (self.wake)();
    }

    /// Marks the view out of date, waking nobody.
    pub(crate) fn mark(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    /// Whether the view was out of date; it no longer is.
    pub(crate) fn answer(&self) -> bool {
        self.dirty.swap(false, Ordering::SeqCst)
    }
}
