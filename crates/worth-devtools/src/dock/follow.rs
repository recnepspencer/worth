//! What vouches for a dock's view: the streams that wake it whenever
//! something its viewer was shown changes or may no longer be shown, and
//! the next instant at which that happens with no wake.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_query_host::{
    AccessWatch, BranchId, Changes, Error as HostError, Frame, RowChange, Session, Timestamp,
};

use crate::error::Error;
use crate::viewer::{Bell, Viewer};

/// The subscriptions behind one viewer's view.
pub(super) struct Follow {
    pub(super) viewer: Viewer,
    pub(super) bell: Arc<Bell>,
    /// The viewer's branch, wherever the session that opened it goes.
    stream: Changes,
    /// The other branches the view names, each shown only while the viewer
    /// may enter it.
    named: BTreeMap<BranchId, AccessWatch>,
    until: Option<Timestamp>,
}

impl Follow {
    pub(super) fn start<P>(
        session: &Session<P>,
        viewer: Viewer,
        bell: Arc<Bell>,
    ) -> Result<Self, Error> {
        let stream = session.changes_on(viewer.branch)?;
        let rung = bell.clone();
        stream.on_dirty(move || rung.ring())?;
        Ok(Self {
            viewer,
            bell,
            stream,
            named: BTreeMap::new(),
            until: None,
        })
    }

    /// When the viewer's rights next move with no commit and no wake.
    pub(super) fn until(&self) -> Option<Timestamp> {
        self.until
    }

    /// The row changes since the last poll. What lapses while the view is
    /// being read lies after the boundary taken here first, so the next
    /// refresh reads again. Refused once the viewer may not enter the
    /// branch; the stream stays, to wake the dock if it may again.
    pub(super) fn poll(&mut self) -> Result<Frame<u64, Vec<RowChange>>, HostError> {
        self.until = None;
        let mut until = self.stream.next_posture_boundary()?;
        self.named.retain(|_, watch| {
            // Refused for a branch the viewer lost: no longer named.
            let Ok(boundary) = watch.next_posture_boundary() else {
                return false;
            };
            until = until.into_iter().chain(boundary).min();
            true
        });
        self.until = until;
        self.stream.poll()
    }

    /// Watches exactly the branches in `named` besides the viewer's own;
    /// answers whether it watched them all already. If not, they were read
    /// with nothing yet to say whether that still stands: read again.
    pub(super) fn vouches<P>(
        &mut self,
        session: &Session<P>,
        mut named: BTreeSet<BranchId>,
    ) -> Result<bool, Error> {
        named.remove(&self.viewer.branch);
        self.named.retain(|branch, _| named.contains(branch));
        named.retain(|branch| !self.named.contains_key(branch));
        for branch in &named {
            let bell = self.bell.clone();
            let watch = session.watch_access(*branch, move || bell.ring())?;
            self.named.insert(*branch, watch);
        }
        Ok(named.is_empty())
    }
}
