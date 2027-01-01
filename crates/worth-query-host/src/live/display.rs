//! A display drains the broad cursor, before any row suppression. Only
//! delivery of an answer or a refusal pays its debt. A dropped offer keeps both its pin and time.
use std::sync::Arc;

use crate::Shown;
use worth_value::Timestamp;

use super::Changes;
use crate::{EdgeChange, Error, ReadHead, RowChange, Session};

/// The next turn of an unpaced display. Withdrawal precedes any gesture check.
pub enum DisplayFrame<P> {
    Quiet,
    Pending { until: Timestamp },
    Withdrawn,
    Offered(Offer<P>),
}

pub enum DisplayChange<P> {
    Reset,
    Step {
        from: ReadHead<P>,
        rows: Vec<RowChange>,
        edges: Vec<EdgeChange>,
    },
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
pub struct DisplayFrames<P> {
    pub(super) changes: Changes,
    accepted: Option<Arc<Shown<P>>>,
    offered: Option<Arc<Shown<P>>>,
    deadline: Option<Timestamp>,
    renew: bool,
    reset: bool,
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    #[inline]
    pub fn frames(&self) -> Result<DisplayFrames<P>, Error> {
        Ok(DisplayFrames::new(self.changes()?))
    }
}

impl<P> DisplayFrames<P> {
    pub(super) fn new(mut changes: Changes) -> Self {
        changes.cursor.follow_purpose = true;
        Self {
            changes,
            accepted: None,
            offered: None,
            deadline: None,
            renew: true,
            reset: false,
        }
    }

    /// The subscription driving these frames, for wake registration.
    pub fn changes(&self) -> &Changes {
        &self.changes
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

    pub(super) fn withdraw(&mut self) {
        self.accepted = None;
        self.offered = None;
        self.deadline = None;
        self.reset = false;
        self.renew = true;
        self.changes.cursor.delivered();
    }

    /// Recheck disclosure after a failed read. A new data commit alone
    /// supersedes the offer but leaves the accepted bundle intact.
    pub fn withdrawn(&mut self) -> Result<bool, Error> {
        self.changes.cursor.core().require_open()?;
        let held = self.accepted.is_some() || self.offered.is_some();
        let wake = match self.changes.cursor.poll() {
            Ok(wake) => wake,
            Err(ref e)
                if held
                    && matches!(
                        worth_query_runtime::error_inner(e),
                        worth_query_runtime::ErrorInner::Authz(_)
                            | worth_query_runtime::ErrorInner::ReleaseUnavailable
                    ) =>
            {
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
        Ok(Shown::from_view(core, reader, head, view, as_of))
    }

    pub fn poll(&mut self) -> Result<DisplayFrame<P>, Error> {
        self.offer(true)
    }

    // A watch computes its own value. Only the screen renderer needs a diff.
    pub(super) fn offer(&mut self, diff: bool) -> Result<DisplayFrame<P>, Error> {
        if self.withdrawn()? {
            return Ok(DisplayFrame::Withdrawn);
        }
        let now = self.changes.cursor.core().now()?;
        if self.deadline.is_some_and(|at| now >= at) {
            self.deadline = None;
            self.renew();
        }
        if !self.renew && !self.changes.cursor.owed().any() {
            return Ok(DisplayFrame::Quiet);
        }
        let shown = match &self.offered {
            // A dropped sibling batch must not donate its losing deadlines
            // to a retry. Retain the exact offered identity and sample.
            Some(prior) => Arc::new(prior.reoffer()?),
            None => Arc::new(self.sample(now)?),
        };
        let change = match self.shown() {
            Some(old) if diff && !self.reset => DisplayChange::Step {
                from: old.pin().clone(),
                rows: shown.pin().inner.row_changes(&old.pin().inner)?,
                edges: shown.pin().inner.edge_changes(&old.pin().inner)?,
            },
            _ => DisplayChange::Reset,
        };
        self.offered = Some(shown.clone());
        Ok(DisplayFrame::Offered(Offer { shown, change }))
    }

    pub(super) fn holds(&self, offer: &Offer<P>) -> bool {
        self.offered
            .as_ref()
            .is_some_and(|s| s.same_offer(&offer.shown))
    }

    /// Install only the exact state read, with the earliest sibling deadline.
    pub fn accept(&mut self, offer: Offer<P>) -> Result<Accepted, Error> {
        self.finish(offer, Ok(()))
    }

    /// Deliver a declined question once. Other preparation errors leave the
    /// offer available for retry. A superseded refusal is never released.
    pub fn refuse(&mut self, offer: Offer<P>, error: Error) -> Result<Accepted, Error> {
        self.finish(offer, Err(error))
    }

    fn finish(&mut self, offer: Offer<P>, result: Result<(), Error>) -> Result<Accepted, Error> {
        use worth_query_runtime::{refusal_does_not_wedge, OfferDisposition};
        let declined = result.as_ref().is_err_and(|error| {
            matches!(
                worth_query_runtime::error_inner(error),
                worth_query_runtime::ErrorInner::QuestionDeclined { .. }
            )
        });
        let next = refusal_does_not_wedge(result.is_err(), declined);
        if matches!(next, OfferDisposition::Offered) {
            return result.map(|()| Accepted::Superseded);
        }
        if self.withdrawn()? {
            return Ok(Accepted::Withdrawn);
        }
        if !self.holds(&offer) {
            return Ok(Accepted::Superseded);
        }
        let pinned = offer.shown.pin().pinned()?;
        let until = pinned.origin().next_deadline()?;
        let deadline = until.into_iter().chain(self.deadline).min();
        // The cursor just invalidated any disclosed supersession. A later
        // commit remains queued for the next poll, even after delivered().
        match pinned.release_offer(deadline) {
            Ok(()) => {}
            Err(ref e)
                if matches!(
                    worth_query_runtime::error_inner(e),
                    worth_query_runtime::ErrorInner::ReleaseUnavailable
                ) =>
            {
                if self.withdrawn()? {
                    return Ok(Accepted::Withdrawn);
                }
                self.renew();
                return Ok(Accepted::Superseded);
            }
            Err(error) => return Err(error),
        }
        self.accepted = matches!(next, OfferDisposition::Shown).then_some(offer.shown);
        self.offered = None;
        self.deadline = until;
        self.renew = false;
        self.reset = false;
        self.changes.cursor.delivered();
        result.map(|()| Accepted::Shown)
    }
}
