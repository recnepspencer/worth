//! One audience shares a single relational watch. The spine routes each
//! disclosed change to just the matching query windows before counting lag.
use super::{Live, LiveCursor, Pace};
use crate::home::Core;
use crate::session::Watches;
use crate::{DisclosedEntity, Error, Session};
use std::sync::{Arc, Mutex, Weak};
use worth_id::BranchId;
use worth_query_decl::{Declares, WorthQuery};
use worth_relational::{Reader, Subscription};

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
        P: Declares<Q>,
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
    page::{Held, State},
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
type Evaluated<E> = (PageFrame<E>, Vec<DisclosedEntity<E>>);

impl<P: 'static> ImmediatePages<P> {
    pub fn delivery(&self) -> Result<LiveDelivery, Error> {
        Ok(LiveDelivery(Arc::downgrade(&self.subscription)))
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
    pub fn page<Q: WorthQuery>(
        self: &Arc<Self>,
        query: Q,
    ) -> Result<
        impl FnMut(Prior<'_, Q::From>) -> Result<Evaluated<Q::From>, Error> + Send + 'static,
        Error,
    >
    where
        P: Declares<Q>,
    {
        let params = query.into_params()?.into_boxed_slice();
        let pages = self.clone();
        let mut seen = 0;
        Ok(move |prior: Prior<'_, Q::From>| pages.evaluate::<Q>(&params, &mut seen, prior))
    }

    fn evaluate<Q: WorthQuery>(
        &self,
        params: &[worth_query_decl::QueryParam],
        seen: &mut u64,
        prior: Prior<'_, Q::From>,
    ) -> Result<Evaluated<Q::From>, Error> {
        let revision = self.revision.load(Ordering::Acquire);
        if revision == *seen && prior.is_some() {
            return Ok((Frame::Quiet, Vec::new()));
        }
        let (branch, reader) = self.subscription.audience();
        self.core.open_view(branch, reader, None)?;
        let audience = (self.core.clone(), branch, reader);
        self.subscription.poll()?;
        let mut held = prior.map(|rows| Held::Page {
            rows: rows
                .iter()
                .map(|row| (row.entity(), row.slots().clone()))
                .collect(),
            folded: None,
        });
        let mut retry = false;
        let mut state = State {
            params,
            held: &mut held,
            admitted: &mut Admitted::new(true, None),
            retry: &mut retry,
        };
        let frame = evaluate_page::<P, Q>(&audience, &mut state, false)?;
        if retry {
            return Ok((
                Frame::Pending {
                    until: worth_relational::tick_of(audience.0.now()?),
                },
                Vec::new(),
            ));
        }
        *seen = revision;
        let Some(frame) = frame else {
            return Ok((Frame::Quiet, Vec::new()));
        };
        let Some(Held::Page { rows, .. }) = held else {
            return Err(Error::LiveClosed);
        };
        let rows = rows
            .iter()
            .cloned()
            .map(|(id, slots)| DisclosedEntity::new(id, slots))
            .collect();
        Ok((frame, rows))
    }
}
