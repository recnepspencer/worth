//! A display drains the broad cursor, before any row suppression. Only
//! acceptance pays its debt. A dropped offer keeps both its pin and time.
use std::sync::Arc;

use worth_relational::ExpectedHeadToken;
use worth_value::Timestamp;

use super::Changes;
use crate::{EdgeChange, Error, PinnedSnapshot, RowChange, Session};

/// An opaque identity for one offered state. Clone it into a job's question.
#[derive(Clone, Debug)]
pub struct ViewKey(Arc<()>);

impl PartialEq for ViewKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ViewKey {}

/// A snapshot and its own conditional head, sampled together.
pub struct Shown<P> {
    head: ExpectedHeadToken,
    pin: PinnedSnapshot<P>,
    as_of: Timestamp,
    view: ViewKey,
}

impl<P> Shown<P> {
    pub fn head(&self) -> &ExpectedHeadToken {
        &self.head
    }
    pub fn pin(&self) -> &PinnedSnapshot<P> {
        &self.pin
    }
    pub fn as_of(&self) -> Timestamp {
        self.as_of
    }
    pub fn view(&self) -> &ViewKey {
        &self.view
    }
}

/// The next turn of an unpaced display. Withdrawal precedes any gesture check.
pub enum DisplayFrame<P> {
    Quiet,
    Pending { until: Timestamp },
    Withdrawn,
    Offered(Offer<P>),
}

/// The incremental part of an offer, always relative to the accepted pin.
pub struct DisplayStep<P> {
    from: PinnedSnapshot<P>,
    rows: Vec<RowChange>,
    edges: Vec<EdgeChange>,
}

impl<P> DisplayStep<P> {
    pub fn from(&self) -> &PinnedSnapshot<P> {
        &self.from
    }
    pub fn rows(&self) -> &[RowChange] {
        &self.rows
    }
    pub fn edges(&self) -> &[EdgeChange] {
        &self.edges
    }
}

pub enum DisplayChange<P> {
    Reset,
    Step(DisplayStep<P>),
}

/// Read all siblings before consuming this offer. Dropping it acknowledges nothing.
#[must_use]
pub struct Offer<P> {
    shown: Arc<Shown<P>>,
    change: DisplayChange<P>,
}

impl<P> Offer<P> {
    pub fn shown(&self) -> &Shown<P> {
        &self.shown
    }
    pub fn change(&self) -> &DisplayChange<P> {
        &self.change
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Accepted {
    Shown,
    Superseded,
    Withdrawn,
}

/// One screen following a session, with at most one accepted and one offered pin.
pub struct LiveDisplay<P> {
    changes: Changes,
    accepted: Option<Arc<Shown<P>>>,
    offered: Option<Arc<Shown<P>>>,
    deadline: Option<Timestamp>,
    renew: bool,
    reset: bool,
}

impl<P> Session<P> {
    #[inline]
    pub fn live_display(&self) -> Result<LiveDisplay<P>, Error> {
        let mut changes = self.changes()?;
        changes.cursor.follow_purpose = true;
        Ok(LiveDisplay {
            changes,
            accepted: None,
            offered: None,
            deadline: None,
            renew: false,
            reset: false,
        })
    }
}

impl<P> LiveDisplay<P> {
    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        self.changes.cursor.rouse(wake)
    }

    pub fn shown(&self) -> Option<&Shown<P>> {
        self.accepted.as_deref()
    }

    /// Request a fresh token after a conditional command refused HeadMoved.
    pub fn renew(&mut self) {
        self.renew = true;
        self.offered = None;
    }

    pub fn next_wake(&self) -> Result<Option<Timestamp>, Error> {
        self.changes.cursor.earliest_wake(self.deadline)
    }

    fn withdraw(&mut self) {
        self.accepted = None;
        self.offered = None;
        self.deadline = None;
        self.reset = false;
        self.renew = false;
        self.changes.cursor.delivered();
    }

    /// Recheck disclosure after a failed read. A new data commit alone
    /// supersedes the offer but leaves the accepted bundle intact.
    pub fn withdrawn(&mut self) -> Result<bool, Error> {
        self.changes.cursor.core().require_open()?;
        let held = self.accepted.is_some() || self.offered.is_some();
        let wake = match self.changes.cursor.poll() {
            Ok(wake) => wake,
            Err(Error::Authz(_) | Error::ReleaseUnavailable) if held => {
                self.withdraw();
                return Ok(true);
            }
            Err(e) => return Err(e),
        };
        if wake.disclosure_changed || wake.fresh.left.is_some() {
            self.withdraw();
            return Ok(held);
        }
        self.reset |= wake.overflow;
        if wake.fresh.any() {
            self.offered = None;
        }
        Ok(false)
    }

    fn sample(&self, as_of: Timestamp) -> Result<Shown<P>, Error> {
        let core = self.changes.cursor.core();
        let reader = self.changes.cursor.reader();
        let view = core.open_view(self.changes.cursor.branch(), reader, None)?;
        let (head, _) = core.release_through(&view.view, || view.view.branch_head())?;
        Ok(Shown {
            head,
            pin: PinnedSnapshot::from_view(core, view, reader),
            as_of,
            view: ViewKey(Arc::new(())),
        })
    }

    pub fn poll(&mut self) -> Result<DisplayFrame<P>, Error> {
        if self.withdrawn()? {
            return Ok(DisplayFrame::Withdrawn);
        }
        let now = self.changes.cursor.core().now()?;
        if self.deadline.is_some_and(|at| now >= at) {
            self.deadline = None;
            self.renew();
        }
        if self.accepted.is_some() && !self.renew && !self.changes.cursor.owed().any() {
            return Ok(DisplayFrame::Quiet);
        }
        let shown = match &self.offered {
            Some(prior) => prior.clone(),
            None => Arc::new(self.sample(now)?),
        };
        let change = match self.shown() {
            Some(old) if !self.reset => DisplayChange::Step(DisplayStep {
                from: old.pin.clone(),
                rows: PinnedSnapshot::diff_from(&shown.pin, &old.pin)?,
                edges: PinnedSnapshot::edge_diff_from(&shown.pin, &old.pin)?,
            }),
            _ => DisplayChange::Reset,
        };
        self.offered = Some(shown.clone());
        Ok(DisplayFrame::Offered(Offer { shown, change }))
    }

    /// Install only the exact state read, with the earliest sibling deadline.
    pub fn accept(&mut self, offer: Offer<P>, until: Option<Timestamp>) -> Result<Accepted, Error> {
        if self.withdrawn()? {
            return Ok(Accepted::Withdrawn);
        }
        if !self
            .offered
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, &offer.shown))
        {
            return Ok(Accepted::Superseded);
        }
        let deadline = until.into_iter().chain(self.deadline).min();
        // The cursor just invalidated any disclosed supersession. A later
        // commit remains queued for the next poll, even after delivered().
        match offer.shown.pin.pinned()?.release_offer(deadline) {
            Ok(()) => {}
            Err(Error::ReleaseUnavailable) => {
                if self.withdrawn()? {
                    return Ok(Accepted::Withdrawn);
                }
                self.renew();
                return Ok(Accepted::Superseded);
            }
            Err(error) => return Err(error),
        }
        self.accepted = Some(offer.shown);
        self.offered = None;
        self.deadline = until;
        self.renew = false;
        self.reset = false;
        self.changes.cursor.delivered();
        Ok(Accepted::Shown)
    }
}
