//! A page whose consumer relays it without row handles. It keeps no pacing
//! graph and no ranked index between evaluations, only an interest in what
//! its query reads, so a commit elsewhere costs its consumer nothing.
use std::marker::PhantomData;
use std::sync::Arc;

use worth_home::Subscription;
use worth_query_decl::lowering::QueryParam;
use worth_query_decl::lowering::WorthQuery;
use worth_signal::DirtySignal;

use super::admitted::Admitted;
use super::delta::evaluate_page;
use super::demand::Demand;
use super::page::{Held, State, Ties};
use super::{Frame, LiveDelivery, LiveStreamController, Pace, RowDelta};
use crate::query::{self, QueryPage, Serves};
use crate::{DisclosedEntity, Error};

/// One query's page on a shared audience watch, evaluated against the rows
/// its consumer last relayed.
pub struct RelayedPage<P, Q> {
    subscription: Arc<Subscription>,
    /// Kept open for the next page of the same reader to share. Dropped
    /// after the subscription, which it then forgets.
    audience: Audience<P>,
    params: Box<[QueryParam]>,
    /// Raised by every wake, before the consumer hears of it.
    dirty: DirtySignal,
    /// Held only while a refused evaluation waits to be tried again.
    active: Option<Arc<Demand>>,
    query: PhantomData<fn() -> Q>,
}

struct Audience<P>(Arc<LiveStreamController<P>>);

impl<P> Drop for Audience<P> {
    fn drop(&mut self) {
        self.0.prune();
    }
}

type Prior<'a, E> = Option<&'a [Arc<DisclosedEntity<E>>]>;
type Evaluated<E> = (
    Frame<QueryPage<E>, Vec<RowDelta<E>>>,
    Vec<DisclosedEntity<E>>,
);

impl<P, Q: WorthQuery> RelayedPage<P, Q> {
    pub(super) fn open(
        audience: &Arc<LiveStreamController<P>>,
        query: Q,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let core = audience.core();
        query::registered::<Q>(core)?;
        let params = query.into_params()?.into_boxed_slice();
        let footprint = query::footprint(core, &Q::QUERY, &params, Serves::Page(&[]))?;
        // Armed before the first evaluation, so no commit falls between.
        let dirty = DirtySignal::new(wake);
        let subscription = audience.interest()?;
        subscription.reread_on(dirty.clone())?;
        subscription.narrow(footprint)?;
        Ok(Self {
            subscription,
            audience: Audience(audience.clone()),
            params,
            dirty,
            active: None,
            query: PhantomData,
        })
    }

    /// The fence the last evaluation stands behind, and the deadline of the
    /// retry a refused one waits for.
    pub fn delivery(&self) -> LiveDelivery {
        let demand = self.active.as_ref().map(Arc::downgrade);
        LiveDelivery(
            Arc::downgrade(&self.subscription),
            demand.unwrap_or_default(),
        )
    }

    /// The next instant the reader's authority moves with no commit.
    pub fn next_posture_boundary(&self) -> Result<Option<worth_value::Timestamp>, Error> {
        let (branch, reader) = self.audience.0.audience();
        self.audience.0.core().open_view(branch, reader, None)?;
        Ok(self.subscription.next_posture_boundary()?)
    }

    /// Evaluate against the consumer's last disclosed rows. Pass None on
    /// first use. A Reset or Delta supplies the replacement baseline from
    /// the same evaluation. Quiet and Pending leave it untouched. Prior rows
    /// are only compared, never used to admit or populate a result.
    /// Then ask [`delivery`](Self::delivery) for authority and graph deadlines.
    /// Rows alike under the query's declared order keep the places `prior`
    /// gives them and newcomers follow by their selected values, never by
    /// row handle, so a consumer that relays the page without handles
    /// tells nothing of commits the reader cannot see. The page of a Reset
    /// has no cursor, since cursors resume in handle order.
    pub fn evaluate(&mut self, prior: Prior<'_, Q::From>) -> Result<Evaluated<Q::From>, Error> {
        let core = self.audience.0.core();
        let dirty = self.dirty.take();
        let changed = dirty || (prior.is_none() && self.active.is_none());
        if !changed && self.active.is_none() {
            return Ok((Frame::Quiet, Vec::new()));
        }
        let demand = (self.active).get_or_insert_with(|| Arc::new(Demand::new(Pace::immediate())));
        let mut held = None;
        let frame = demand.poll(
            core,
            worth_query_runtime::PollPlan::Paced { changed },
            || {
                let (branch, reader) = self.audience.0.audience();
                core.open_view(branch, reader, None)?;
                // Drained before the head is read, which rearms the wake.
                self.subscription.poll()?;
                held = prior.map(|rows| Held::Page {
                    rows: rows
                        .iter()
                        .map(|row| (row.entity(), row.slots().clone()))
                        .collect(),
                    folded: None,
                    next: None,
                });
                let mut state = State {
                    params: &self.params,
                    held: &mut held,
                    admitted: &mut Admitted::new(true, None),
                    seen: &mut None,
                    ties: Ties::Arrival,
                };
                evaluate_page::<P, Q>(&(core.clone(), branch, reader), &mut state)
            },
        );
        if demand.next_wake().is_none() {
            self.active = None;
        }
        let frame = frame?;
        if matches!(frame, Frame::Pending { .. } | Frame::Quiet) {
            return Ok((frame, Vec::new()));
        }
        let Some(Held::Page { rows, .. }) = held else {
            return Err(Error::live_closed());
        };
        let rows = rows
            .iter()
            .cloned()
            .map(|(id, slots)| DisclosedEntity::new(id, slots))
            .collect();
        Ok((frame, rows))
    }
}
