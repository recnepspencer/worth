//! One audience shares a single relational watch. The spine routes each
//! disclosed change to just the matching query windows before counting lag.
use super::{Live, LiveCursor, Pace};
use crate::home::Core;
use crate::session::Watches;
use crate::{Error, Session};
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
    page::{evaluate_page, Held, State},
    Frame, LiveDelivery, PageFrame,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// A single audience wake for immediate pages. The interrupt fence spans
/// every attached page. A commit can require a fresh evaluation of any of
/// them, but equivalent disclosures are still suppressed by evaluate_page.
pub struct ImmediatePages<P> {
    cursor: Mutex<LiveCursor>,
    revision: Arc<AtomicU64>,
    recent: Mutex<Weak<Held>>,
    program: std::marker::PhantomData<fn() -> P>,
}
impl<P> LiveStreamController<P> {
    /// Share one cursor without keeping a pacing graph or a ranked index per
    /// parameter set. Rebuild on a dirty edge using the normal live evaluator.
    pub fn immediate_pages(
        &self,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<ImmediatePages<P>, Error> {
        let cursor = self.cursor()?;
        let revision = Arc::new(AtomicU64::new(1));
        let mark = revision.clone();
        cursor.on_dirty(move || {
            mark.fetch_add(1, Ordering::Release);
            wake();
        })?;
        Ok(ImmediatePages {
            recent: Mutex::default(),
            cursor: Mutex::new(cursor),
            revision,
            program: std::marker::PhantomData,
        })
    }
}
impl<P: 'static> ImmediatePages<P> {
    pub fn delivery(&self) -> Result<LiveDelivery, Error> {
        self.cursor.lock()?.delivery()
    }
    pub fn next_posture_boundary(&self) -> Result<Option<worth_value::Timestamp>, Error> {
        self.cursor.lock()?.next_posture_boundary()
    }

    /// Evaluate at most once per wake, except when the posture moved during
    /// evaluation. Pending keeps the previously delivered page intact.
    pub fn page<Q: WorthQuery>(
        self: &Arc<Self>,
        query: Q,
    ) -> Result<impl FnMut() -> Result<PageFrame<Q::From>, Error> + Send + 'static, Error>
    where
        P: Declares<Q>,
    {
        let params = query.into_params()?;
        let pages = self.clone();
        let mut seen = 0;
        let mut last: Option<Arc<Held>> = None;
        Ok(move || pages.evaluate::<Q>(&params, &mut seen, &mut last))
    }

    fn evaluate<Q: WorthQuery>(
        &self,
        params: &[worth_query_decl::QueryParam],
        seen: &mut u64,
        last: &mut Option<Arc<Held>>,
    ) -> Result<PageFrame<Q::From>, Error> {
        let revision = self.revision.load(Ordering::Acquire);
        if revision == *seen {
            return Ok(Frame::Quiet);
        }
        let audience = {
            let mut cursor = self.cursor.lock()?;
            cursor.poll()?;
            (cursor.core().clone(), cursor.branch(), cursor.reader())
        };
        let mut held = last.as_deref().cloned();
        let mut retry = false;
        let mut state = State {
            params,
            held: &mut held,
            admitted: &mut Admitted::new(true, None),
            retry: &mut retry,
        };
        let frame = evaluate_page::<P, Q>(&audience, &mut state, false)?;
        if retry {
            return Ok(Frame::Pending {
                until: worth_relational::tick_of(audience.0.now()?),
            });
        }
        if frame.is_some()
            && let Some(page) = held
        {
            // Distinct parameter sets often disclose the same page. Only
            // identical rows of this same audience may share that storage.
            let mut recent = self.recent.lock()?;
            let shared = recent
                .upgrade()
                .filter(|prior| **prior == page)
                .unwrap_or_else(|| Arc::new(page));
            *recent = Arc::downgrade(&shared);
            *last = Some(shared);
        }
        *seen = revision;
        Ok(frame.unwrap_or(Frame::Quiet))
    }
}
