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
