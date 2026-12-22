//! One audience shares a single relational watch. The spine routes each
//! disclosed change to just the matching query windows before counting lag.
use super::{Live, LiveCursor, Pace};
use crate::home::Core;
use crate::query;
use crate::session::Watches;
use crate::{DisclosedEntity, Error, Session};
use std::sync::{Arc, Mutex, Weak};
use worth_home::Subscription;
use worth_id::BranchId;
use worth_query_decl::{Declares, Query, WorthQuery};
use worth_relational::Reader;

pub struct LiveStreamController<P> {
    core: Arc<Core>,
    branch: BranchId,
    reader: Reader,
    watches: Arc<Mutex<Watches>>,
    queries: Mutex<Vec<Weak<Subscription>>>,
    program: std::marker::PhantomData<fn() -> P>,
}

impl<P> Session<P> {
    /// Multiplex queries on this session's current branch and purpose.
    /// Later session switches cannot retarget an existing audience.
    pub fn live_streams(&self) -> Result<LiveStreamController<P>, Error> {
        Ok(LiveStreamController {
            core: self.core.clone(),
            branch: self.branch()?,
            reader: self.reader(),
            watches: self.watches.clone(),
            queries: Mutex::default(),
            program: std::marker::PhantomData,
        })
    }
}

impl<P> LiveStreamController<P> {
    /// Open a query on the shared audience watch, tracked by the opening session.
    pub fn live<Q: WorthQuery>(&self, query: Q, pace: Pace) -> Result<Live<P, Q>, Error>
    where
        P: Declares<Query, Q>,
    {
        Live::open(self.cursor()?, &self.watches, query, pace)
    }

    fn cursor(&self) -> Result<LiveCursor, Error> {
        self.core.admit(crate::lifecycle::FrontDoorOp::Live)?;
        self.core.open_view(self.branch, self.reader, None)?;
        let mut queries = self.queries.lock()?;
        queries.retain(|q| q.strong_count() != 0);
        let subscription = Arc::new(match queries.iter().find_map(Weak::upgrade) {
            Some(existing) => existing.share()?,
            None => self.core.rel.subscribe(self.branch, self.reader)?,
        });
        queries.push(Arc::downgrade(&subscription));
        Ok(LiveCursor::attached(
            &self.core,
            self.branch,
            self.reader,
            subscription,
            Weak::new(),
        ))
    }
}

use super::{
    admitted::Admitted,
    delta::evaluate_page,
    demand::Demand,
    page::{Held, State, Ties},
    Frame, LiveDelivery, PageFrame,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// A single audience wake for immediate pages. The interrupt fence spans
/// every attached page. A commit can require a fresh evaluation of any of
/// them, but equivalent disclosures are still suppressed by evaluate_page.
pub struct ImmediatePages<P> {
    core: Arc<Core>,
    subscription: Arc<Subscription>,
    revision: Arc<AtomicU64>,
    program: std::marker::PhantomData<fn() -> P>,
}
impl<P> LiveStreamController<P> {
    /// Share one cursor without keeping a pacing graph or a ranked index per
    /// parameter set. Rebuild on a dirty edge using the normal live evaluator.
    pub fn immediate_pages(
        &self,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<ImmediatePages<P>, Error> {
        self.core.admit(crate::lifecycle::FrontDoorOp::Live)?;
        self.core.open_view(self.branch, self.reader, None)?;
        let revision = Arc::new(AtomicU64::new(1));
        let mark = revision.clone();
        let subscription =
            self.core
                .rel
                .subscribe_invalidations(self.branch, self.reader, move || {
                    mark.fetch_add(1, Ordering::Release);
                    wake();
                })?;
        Ok(ImmediatePages {
            core: self.core.clone(),
            subscription: Arc::new(subscription),
            revision,
            program: std::marker::PhantomData,
        })
    }
}
type Prior<'a, E> = Option<&'a [Arc<DisclosedEntity<E>>]>;
type Evaluated<E> = (PageFrame<E>, Vec<DisclosedEntity<E>>, LiveDelivery);

impl<P: 'static> ImmediatePages<P> {
    pub fn delivery(&self) -> Result<LiveDelivery, Error> {
        Ok(LiveDelivery(
            Arc::downgrade(&self.subscription),
            Weak::new(),
        ))
    }
    pub fn next_posture_boundary(&self) -> Result<Option<worth_value::Timestamp>, Error> {
        let (branch, reader) = self.subscription.audience();
        self.core.open_view(branch, reader, None)?;
        Ok(self.subscription.next_posture_boundary()?)
    }

    /// Evaluate against the consumer's last disclosed rows. Pass None on
    /// first use. A Reset or Delta supplies the replacement baseline from
    /// the same evaluation. Quiet and Pending leave it untouched. Prior rows
    /// are only compared, never used to admit or populate a result.
    /// Use the returned delivery fence for authority and graph deadlines.
    /// Rows alike under the query's declared order keep the places `prior`
    /// gives them and newcomers follow by their selected values, never by
    /// row handle, so a consumer that relays the page without handles
    /// tells nothing of commits the reader cannot see. The page of a Reset
    /// has no cursor, since cursors resume in handle order.
    pub fn page<Q: WorthQuery>(
        self: &Arc<Self>,
        query: Q,
    ) -> Result<
        impl FnMut(Prior<'_, Q::From>) -> Result<Evaluated<Q::From>, Error> + Send + 'static,
        Error,
    >
    where
        P: Declares<Query, Q>,
    {
        query::registered::<Q>(&self.core)?;
        let params = query.into_params()?.into_boxed_slice();
        let pages = self.clone();
        let mut seen = 0;
        let mut active = None;
        Ok(move |prior: Prior<'_, Q::From>| {
            pages.evaluate::<Q>(&params, &mut seen, prior, &mut active)
        })
    }

    fn evaluate<Q: WorthQuery>(
        &self,
        params: &[worth_query_decl::QueryParam],
        seen: &mut u64,
        prior: Prior<'_, Q::From>,
        active: &mut Option<Arc<Demand>>,
    ) -> Result<Evaluated<Q::From>, Error> {
        let revision = self.revision.load(Ordering::Acquire);
        let changed = revision != *seen || (prior.is_none() && active.is_none());
        let mut fence = self.delivery()?;
        if !changed && active.is_none() {
            return Ok((Frame::Quiet, Vec::new(), fence));
        }
        let demand = active.get_or_insert_with(|| Arc::new(Demand::new(Pace::immediate())));
        let mut held = None;
        let frame = demand.poll(
            &self.core,
            crate::kernel::PollPlan::Paced { changed },
            || {
                let (branch, reader) = self.subscription.audience();
                self.core.open_view(branch, reader, None)?;
                self.subscription.poll()?;
                held = prior.map(|rows| Held::Page {
                    rows: rows
                        .iter()
                        .map(|row| (row.entity(), row.slots().clone()))
                        .collect(),
                    folded: None,
                });
                let mut state = State {
                    params,
                    held: &mut held,
                    admitted: &mut Admitted::new(true, None),
                    seen: &mut None,
                    ties: Ties::Arrival,
                };
                evaluate_page::<P, Q>(&(self.core.clone(), branch, reader), &mut state)
            },
        );
        *seen = revision;
        if demand.next_wake().is_some() {
            fence.1 = Arc::downgrade(demand);
        } else {
            *active = None;
        }
        let frame = frame?;
        if matches!(frame, Frame::Pending { .. } | Frame::Quiet) {
            return Ok((frame, Vec::new(), fence));
        }
        let Some(Held::Page { rows, .. }) = held else {
            return Err(Error::LiveClosed);
        };
        let rows = rows
            .iter()
            .cloned()
            .map(|(id, slots)| DisclosedEntity::new(id, slots))
            .collect();
        Ok((frame, rows, fence))
    }
}
