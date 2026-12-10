//! Watched queries: a declared query re-evaluated as the branch moves, as
//! the principal's authority changes, and as the watch's temporal policy
//! lets it, paced by worth-signal ([`pacer`]). Each evaluation runs the
//! query through a freshly pinned, disclosed snapshot. Time is the home's
//! clock, so a manual clock drives every decision; a burst of commits
//! inside one window costs one evaluation, and a result equal to the one
//! last delivered is not delivered again. Nothing is evaluated ahead of
//! the poll that delivers it: the first page is evaluated at the first
//! poll, and a change of the principal's posture evaluates at once,
//! whatever the policy holds back, so no page decided under authority
//! since revoked is ever delivered.

mod pacer;

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::{Declares, WorthQuery};
use worth_signal::{Temporal, Tick, TickSpan};
use worth_value::Value;

use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::query::{self, QueryCall, QueryPage};
use crate::read::PinnedSnapshot;
use crate::session::Session;
use crate::Error;
use pacer::Pacer;

/// When a watch re-evaluates after a change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WatchPolicy(Option<Temporal>);

impl WatchPolicy {
    /// At the first poll after each change.
    pub const fn immediate() -> Self {
        Self(None)
    }

    /// Once changes have been quiet for `quiet`: every change restarts it.
    pub const fn debounce(quiet: TickSpan) -> Self {
        Self(Some(Temporal::Debounce(quiet)))
    }

    /// At most once per `window`; a leading throttle evaluates the first
    /// change at once, a trailing one at the end of its window.
    pub const fn throttle(window: TickSpan, leading: bool) -> Self {
        Self(Some(Temporal::Throttle { window, leading }))
    }
}

/// What one poll of a watch delivered.
pub enum WatchDelivery<E> {
    /// The query's first page changed since the last delivery.
    Changed(QueryPage<E>),
    /// A change is waiting for the policy to let it through at `until`.
    Pending { until: Tick },
    /// Nothing changed that the watch has not delivered.
    Quiet,
}

/// One principal's watch of one declared query on one branch.
pub struct QueryWatch<P, Q: WorthQuery> {
    pacer: Pacer,
    params: Vec<Option<Value>>,
    delivered: Option<[u8; 32]>,
    /// Whether no poll has delivered the first page yet.
    fresh: bool,
    program: PhantomData<fn() -> (P, Q)>,
}

impl<P> Session<P> {
    /// A watch of `query` on the session's branch, re-evaluated under
    /// `policy`; its first poll delivers the current page.
    pub fn watch_query<Q: WorthQuery>(
        &self,
        query: Q,
        policy: WatchPolicy,
    ) -> Result<QueryWatch<P, Q>, Error>
    where
        P: Declares<Q>,
    {
        self.core.admit(FrontDoorOp::WatchQuery)?;
        let pacer = Pacer::open(&self.core, (self.branch()?, self.principal()), policy.0)?;
        Ok(QueryWatch {
            pacer,
            params: query.into_params()?,
            delivered: None,
            fresh: true,
            program: PhantomData,
        })
    }
}

impl<P, Q: WorthQuery> QueryWatch<P, Q> {
    /// Delivers the query's page if what the principal observes changed
    /// and the policy lets the re-evaluation through now; the first poll,
    /// and the first after the principal's posture moved, evaluate at once.
    pub fn poll(&mut self) -> Result<WatchDelivery<Q::From>, Error> {
        let (moved, posture_moved) = self.pacer.moved()?;
        let found = match std::mem::take(&mut self.fresh) || posture_moved {
            true => self.now()?,
            false => self.step(moved)?,
        };
        match found {
            Some(page) => Ok(WatchDelivery::Changed(page)),
            None => Ok(match self.pacer.next_wake() {
                Some(until) => WatchDelivery::Pending { until },
                None => WatchDelivery::Quiet,
            }),
        }
    }

    /// How many times the query was evaluated.
    pub fn evaluations(&self) -> u64 {
        self.pacer.evaluations()
    }

    /// Closes the watch: its subscription is released at once, any
    /// evaluation the policy still held is dropped, and every later poll
    /// refuses with [`Error::WatchClosed`].
    pub fn close(&mut self) {
        self.pacer.close();
    }

    /// Evaluates now, whatever the policy holds back, after bringing the
    /// pacing's clock to now; the page, when it differs from the one last
    /// delivered. A change the policy still holds evaluates again when it
    /// is let through, and is delivered only if it differs then.
    fn now(&mut self) -> Result<Option<QueryPage<Q::From>>, Error> {
        let before = self.pacer.evaluations();
        let mut page = self.step(false)?;
        if self.pacer.evaluations() > before {
            return Ok(page);
        }
        let (core, branch, principal) = self.pacer.audience();
        let (params, delivered) = (&self.params, &mut self.delivered);
        self.pacer.counted(&mut || {
            if let Some(found) = evaluate::<P, Q>(&core, (branch, principal), params, delivered)? {
                page = Some(found);
            }
            Ok(())
        })?;
        Ok(page)
    }

    /// Paces one step; the page an evaluation it let through found, when
    /// it differs from the one last delivered.
    fn step(&mut self, moved: bool) -> Result<Option<QueryPage<Q::From>>, Error> {
        let (core, branch, principal) = self.pacer.audience();
        let (params, delivered) = (&self.params, &mut self.delivered);
        let mut page = None;
        self.pacer.step(moved, &mut || {
            if let Some(found) = evaluate::<P, Q>(&core, (branch, principal), params, delivered)? {
                page = Some(found);
            }
            Ok(())
        })?;
        Ok(page)
    }
}

/// Runs `Q` at `branch`'s head as `principal` observes it; the page,
/// unless it equals the one last `delivered`.
fn evaluate<P, Q: WorthQuery>(
    core: &Arc<Core>,
    (branch, principal): (BranchId, EntityId),
    params: &[Option<Value>],
    delivered: &mut Option<[u8; 32]>,
) -> Result<Option<QueryPage<Q::From>>, Error> {
    let snapshot = PinnedSnapshot::<P>::head(core, branch, principal)?;
    let call = QueryCall {
        decl: &Q::QUERY,
        params: params.to_vec(),
        after: None,
    };
    let page: QueryPage<Q::From> = query::run(snapshot.pinned(), call)?;
    let digest = digest(&page);
    if *delivered == Some(digest) {
        return Ok(None);
    }
    *delivered = Some(digest);
    Ok(Some(page))
}

/// The digest of what `page` discloses, row by row.
fn digest<E>(page: &QueryPage<E>) -> [u8; 32] {
    let rows: Vec<Vec<u8>> = (page.rows().iter())
        .map(|row| format!("{:?}{:?}", row.entity(), row.slots()).into_bytes())
        .collect();
    let fields: Vec<&[u8]> = rows.iter().map(Vec::as_slice).collect();
    derive(Domain::Page, &fields)
}
