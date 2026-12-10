//! The one adapter every live front door (a change stream, a query watch,
//! a live aggregate) follows its branch through: a spine subscription for
//! one reader on one branch, refused at every poll once the reader may no
//! longer enter it, before anything is told. The subscription itself
//! follows the reader's authority, so a revocation, a grant reaching it
//! or one of its grant windows opening or lapsing (with no commit at all)
//! arrives as a lag: the handle resynchronizes under the authority that
//! stands now and never serves a row decided under the old.

use std::sync::Arc;

use worth_id::BranchId;
use worth_relational::{Reader, Subscription};
use worth_value::Timestamp;

use crate::home::Core;
use crate::Error;

/// What moved since a cursor's last poll.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Moved {
    /// Commits the reader may observe something of.
    pub(crate) commits: usize,
    /// What the cursor missed: deliveries it fell behind on, commits it
    /// could not be told about, or moves of the reader's posture. Any lag
    /// means re-reading from the head under the authority now.
    pub(crate) lagged: u64,
    /// Moves of the reader's posture through nothing it observes: no lag,
    /// yet its posture's fingerprint moved.
    pub(crate) readopted: u64,
}

impl Moved {
    pub(crate) fn any(self) -> bool {
        self.commits > 0 || self.lagged > 0
    }
}

/// One reader's live position on one branch.
pub(crate) struct LiveCursor {
    core: Arc<Core>,
    subscription: Option<Subscription>,
    branch: BranchId,
    reader: Reader,
}

impl LiveCursor {
    /// A cursor for `reader` on `branch` from now, refused unless it may
    /// enter the branch.
    pub(crate) fn open(core: &Arc<Core>, branch: BranchId, reader: Reader) -> Result<Self, Error> {
        core.open_view(branch, reader, None)?;
        Ok(Self {
            subscription: Some(core.rel.subscribe(branch, reader)?),
            core: core.clone(),
            branch,
            reader,
        })
    }

    pub(crate) fn core(&self) -> &Arc<Core> {
        &self.core
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.branch
    }

    pub(crate) fn reader(&self) -> Reader {
        self.reader
    }

    /// Calls `wake` whenever something the reader may observe lands, or
    /// its posture moves; `wake` should only schedule a poll.
    pub(crate) fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        Ok(self.subscription()?.on_dirty(wake)?)
    }

    /// What moved since the last poll; refused once the reader may no
    /// longer enter the branch, before anything is told: not a lag, not
    /// even that nothing moved.
    pub(crate) fn poll(&self) -> Result<Moved, Error> {
        let subscription = self.subscription()?;
        self.core.open_view(self.branch, self.reader, None)?;
        let (commits, lagged) = subscription.poll()?;
        Ok(Moved {
            commits: commits.len(),
            lagged,
            readopted: subscription.readopted()?,
        })
    }

    /// The first instant after now at which the reader's posture moves
    /// with no commit at all; `None` when none lies ahead. A poll at or
    /// after it finds the cursor lagged, so a caller holding the handle
    /// idle wakes then. Refused, like a poll, once the reader may no
    /// longer enter the branch, so no grant window is told after that, nor
    /// whether the branch still exists.
    pub(crate) fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        let subscription = self.subscription()?;
        self.core.open_view(self.branch, self.reader, None)?;
        Ok(subscription.next_posture_boundary()?)
    }

    /// Releases the subscription; every later call refuses.
    pub(crate) fn close(&mut self) {
        self.subscription = None;
    }

    fn subscription(&self) -> Result<&Subscription, Error> {
        self.subscription.as_ref().ok_or(Error::WatchClosed)
    }
}
