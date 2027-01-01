//! One audience shares a single relational watch. The spine routes each
//! disclosed change to just the matching query windows before counting lag.
use super::{LiveCursor, LivePage, Pace, RelayedPage};
use crate::home::Core;
use crate::session::Watches;
use crate::{Error, Session};
use std::sync::{Arc, Mutex, Weak};
use worth_home::Subscription;
use worth_id::BranchId;
use worth_query_decl::lowering::{Declares, PageSpec, Query};
use worth_relational::Reader;

pub struct LiveStreamController<P> {
    core: Arc<Core>,
    branch: BranchId,
    reader: Reader,
    watches: Arc<Mutex<Watches>>,
    queries: Mutex<Vec<Weak<Subscription>>>,
    program: std::marker::PhantomData<fn() -> P>,
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// Multiplex queries on this session's current branch and purpose.
    /// Later session switches cannot retarget an existing audience.
    #[inline]
    pub fn live_streams(&self) -> Result<LiveStreamController<P>, Error> {
        Ok(LiveStreamController {
            core: self.inner.core.clone(),
            branch: self.current_branch()?,
            reader: self.reader(),
            watches: self.inner.watches.clone(),
            queries: Mutex::default(),
            program: std::marker::PhantomData,
        })
    }
}

impl<P> LiveStreamController<P> {
    /// Open a query on the shared audience watch, tracked by the opening session.
    pub fn live<Q: PageSpec>(&self, query: Q, pace: Pace) -> Result<LivePage<P, Q>, Error>
    where
        P: Declares<Query, Q>,
    {
        LivePage::open(self.cursor()?, &self.watches, query, pace)
    }

    /// A recorded read on the same fixed audience as page subscriptions.
    pub fn watch<Q: crate::Read<P>>(
        &self,
        query: Q,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<crate::Watch<Q::Output>, Error>
    where
        P: worth_query_decl::lowering::ProgramScope,
        Q::Output: Clone + Eq,
    {
        let cursor = self.cursor()?;
        cursor.rouse(wake)?;
        crate::Watch::open::<P, Q>(super::Changes { cursor, seen: None }, query)
    }
    pub fn relayed<Q: PageSpec>(
        self: &Arc<Self>,
        query: Q,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<RelayedPage<P, Q>, Error>
    where
        P: Declares<Query, Q>,
    {
        RelayedPage::open(self, query, wake)
    }

    fn cursor(&self) -> Result<LiveCursor, Error> {
        Ok(LiveCursor::attached(
            &self.core,
            self.branch,
            self.reader,
            self.interest()?,
            Weak::new(),
        ))
    }

    pub(super) fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// The fixed audience every query on it reads as.
    pub(super) fn audience(&self) -> (BranchId, Reader) {
        (self.branch, self.reader)
    }

    /// One more interest on the shared audience watch, told of nothing
    /// until it is narrowed to what its query reads. A watch whose reader's
    /// authority has moved serves only the interests that saw it move.
    pub(super) fn interest(&self) -> Result<Arc<Subscription>, Error> {
        self.core.require_open()?;
        self.core.open_view(self.branch, self.reader, None)?;
        let mut queries = self.queries.lock()?;
        queries.retain(|q| q.strong_count() != 0);
        let mut current = None;
        for watch in queries.iter().filter_map(Weak::upgrade) {
            if watch.continuous_posture()?.is_some() {
                current = Some(watch);
                break;
            }
        }
        let subscription = Arc::new(match current {
            Some(watch) => watch.share()?,
            None => self.core.rel.subscribe(self.branch, self.reader)?,
        });
        queries.push(Arc::downgrade(&subscription));
        Ok(subscription)
    }

    /// Forgets every closed query now, so a parked audience keeps nothing
    /// of the queries that left it.
    pub(super) fn prune(&self) {
        if let Ok(mut queries) = self.queries.lock() {
            queries.retain(|q| q.strong_count() != 0);
            queries.shrink_to_fit();
        }
    }
}
