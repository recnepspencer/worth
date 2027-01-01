//! A live query: a declared query's first page kept current as the branch
//! moves, as the principal's authority changes, and as its [`Pace`] lets
//! it. The subscription watches only the fields the query reads.
//! Each evaluation pins the disclosed head and updates [`Admitted`].
//! The signal graph gates observable changes on monotonic time.
//! Nothing is evaluated ahead of the poll that delivers it: the first page
//! at the first poll, and a change of the principal's posture at once,
//! whatever the pace holds back, so nothing decided under authority since
//! revoked is ever delivered. A grouped view ([`Live::group_by`]) is
//! driven the same way and delivers its buckets instead of a page.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use worth_id::BranchId;
use worth_query_decl::lowering::QueryParam;
use worth_query_decl::lowering::{Declares, FieldRef, Query, WorthQuery};
use worth_relational::Reader;
use worth_value::Timestamp;

use super::admitted::Admitted;
use super::delta::RowDelta;
use super::fold::{Bucket, Fold};
use super::{demand::Demand, Changes};
use super::{Aggregate, Foldable, Frame, LiveCursor, LiveStats, Pace};
use crate::home::Pinned;
use crate::home::{Core, DisclosureFingerprint, Mark};
use crate::query::{self, Matcher, QueryPage, Serves};
use crate::read::PinnedSnapshot;
use crate::session::{LiveId, PageRows, Session, Watches};
use crate::Error;
use worth_query_runtime::plan_poll;

/// What the last frame left the consumer holding.
#[derive(Clone, PartialEq)]
pub(super) enum Held {
    /// A page's rows, with the fold over every row the query admits.
    Page {
        rows: PageRows,
        next: Option<crate::Cursor>,
        folded: Option<Aggregate>,
    },
    /// Every bucket of a grouped fold that holds a row.
    Groups(BTreeMap<Bucket, Aggregate>),
}

/// One principal's live view of one declared query on one branch.
pub struct Live<P, Q> {
    id: LiveId,
    changes: Changes,
    demand: Arc<Demand>,
    evaluations: u64,
    params: Vec<QueryParam>,
    pub(super) held: Option<Held>,
    admitted: Admitted,
    program: PhantomData<fn() -> (P, Q)>,
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// A live view of `query` on the session's branch, re-evaluated under
    /// `pace`; its first poll delivers the current page as `Reset`. It
    /// follows the session onto any branch it later stands on: the first
    /// poll after the move evaluates there at once, and delivers what
    /// differs from the page last delivered.
    #[inline]
    pub fn live<Q: WorthQuery>(&self, query: Q, pace: Pace) -> Result<Live<P, Q>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.core.require_open()?;
        let audience = (self.current_branch()?, self.reader());
        Live::open(
            LiveCursor::open(&self.inner.core, audience, self.standing())?,
            &self.inner.watches,
            query,
            pace,
        )
    }
}

impl<P, Q: WorthQuery> Live<P, Q> {
    pub(super) fn open(
        mut cursor: LiveCursor,
        watches: &Mutex<Watches>,
        query: Q,
        pace: Pace,
    ) -> Result<Self, Error> {
        // Field references of `Q::From` (a grouped key, a fold) reach the
        // registered query's entity's stored bytes.
        query::registered::<Q>(cursor.core())?;
        let reader = cursor.reader();
        let params = query.into_params()?;
        let footprint = query::footprint(cursor.core(), &Q::QUERY, &params, Serves::Page(&[]))?;
        let watch = cursor.narrow(footprint)?;
        let (id, shared) = {
            let mut watches = watches.lock()?;
            (watches.track(reader, watch), watches.shared_page())
        };
        Ok(Live {
            id,
            changes: Changes { cursor, seen: None },
            demand: Arc::new(Demand::new(pace)),
            evaluations: 0,
            params,
            held: None,
            admitted: Admitted::page_rows(shared),
            program: PhantomData,
        })
    }

    /// Also folds `field`, an integer or a counter, over every row the
    /// query admits, and watches it from now on; the next poll delivers a
    /// `Reset` with the fold available via [`Live::folded`].
    #[must_use]
    pub fn with_fold<T: Foldable, const I: u16>(self, field: FieldRef<Q::From, T, I>) -> Self {
        self.refold(true, Fold::of(field.index()))
    }

    /// The live query, its page kept when `ranked`, folding by `fold` and
    /// watching what it reads from now on; it starts afresh.
    pub(super) fn refold(self, ranked: bool, fold: Fold) -> Self {
        self.demand.clear();
        let mut live = Live {
            id: self.id,
            changes: Changes {
                seen: None,
                ..self.changes
            },
            demand: self.demand,
            evaluations: self.evaluations,
            params: self.params,
            held: None,
            admitted: Admitted::new(ranked, Some(fold)),
            program: PhantomData,
        };
        // A footprint that cannot be lowered now is refused by the first
        // poll, which narrows again while the query is fresh.
        let _unwatched = live.watch();
        live
    }

    /// The frame since the last poll, when what the principal observes
    /// changed and the pace lets the re-evaluation through now; the first
    /// poll, and the first after the principal's posture moved, evaluate
    /// at once.
    pub fn poll(&mut self) -> Result<Frame<QueryPage<Q::From>, Vec<RowDelta<Q::From>>>, Error> {
        self.evaluate(super::delta::evaluate_page::<P, Q>)
    }

    /// The last delivered page, detached one row at a time for a reset encoder.
    pub fn admitted_rows(&self) -> impl Iterator<Item = crate::DisclosedEntity<Q::From>> + '_ {
        let rows = match &self.held {
            Some(Held::Page { rows, .. }) => rows.as_ref(),
            Some(Held::Groups(_)) | None => &[],
        };
        rows.iter().map(|(entity, slots)| {
            crate::DisclosedEntity::new(
                *entity,
                slots
                    .iter()
                    .map(|slot| slot.as_ref().map(worth_authz::DisclosedField::detached))
                    .collect(),
            )
        })
    }

    /// Continuation of the last delivered page, for representation validators.
    pub fn admitted_next(&self) -> Option<&crate::Cursor> {
        match &self.held {
            Some(Held::Page { next, .. }) => next.as_ref(),
            Some(Held::Groups(_)) | None => None,
        }
    }

    /// The fold as of the last frame; `None` if no fold is configured or
    /// before the first poll.
    pub fn folded(&self) -> Option<Aggregate> {
        match &self.held {
            Some(Held::Page { folded, .. }) => *folded,
            Some(Held::Groups(_)) | None => None,
        }
    }
}

/// None discards an evaluation whose disclosure changed while it ran.
pub(super) type Evaluate<D> =
    fn(&(Arc<Core>, BranchId, Reader), &mut State<'_>) -> Result<Option<D>, Error>;

impl<P, Q: WorthQuery> Live<P, Q> {
    /// Authority moves and first reads bypass pacing.
    pub(super) fn evaluate<R, D>(
        &mut self,
        evaluate: Evaluate<Frame<R, D>>,
    ) -> Result<Frame<R, D>, Error> {
        let awaiting = self.changes.seen.is_none() && self.demand.awaiting_authority()?;
        let first = self.held.is_none() && !awaiting;
        if first && self.admitted.fold().is_some() {
            self.watch()?;
        }
        let (wake, plan) = Self::drive(&mut self.changes, first, awaiting)?;
        self.admitted.adopt(wake.fresh);
        let cursor = &self.changes.cursor;
        let audience = (cursor.core().clone(), cursor.branch(), cursor.reader());
        let answer = self.demand.poll(&audience.0, plan, || {
            self.evaluations += 1;
            let mut state = State {
                params: &self.params,
                held: &mut self.held,
                admitted: &mut self.admitted,
                seen: &mut self.changes.seen,
                ties: Ties::Handle,
            };
            let result = evaluate(&audience, &mut state);
            if !matches!(result, Ok(Some(_))) {
                *state.seen = None;
            }
            result
        });
        self.changes.settle(answer)
    }

    /// Next paced change or retry on the home's monotonic microsecond clock.
    pub fn next_wake(&self) -> Option<worth_signal::Tick> {
        self.demand.next_wake()
    }

    pub(crate) fn id_inner(&self) -> LiveId {
        self.id
    }

    /// Calls `wake` whenever a commit the principal may observe lands on
    /// the branch, or its authority there moves; `wake` should only
    /// schedule a poll.
    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        self.changes.cursor.rouse(wake)
    }

    /// When the principal's authority on the branch next moves with no
    /// commit at all: a live query held idle polls then, and evaluates at
    /// once.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.changes.cursor.earliest_wake(None)
    }

    /// Fence queued output across writes, including a silent readoption
    /// of a posture change through entities the audience cannot observe.
    pub fn delivery(&self) -> Result<super::LiveDelivery, Error> {
        self.changes.cursor.delivery(&self.demand)
    }

    /// What the live query has cost: every figure counts only what the
    /// principal observes.
    pub(crate) fn stats_inner(&self) -> LiveStats {
        let touched = self.admitted.touched;
        LiveStats {
            evaluations: self.evaluations,
            wakes_delivered: self.changes.cursor.wakes(),
            last_rows_touched: touched.rows,
            last_buckets_touched: touched.buckets,
            fold_work: self.admitted.fold().map_or(0, Fold::work),
            used_bulk_rebuild: touched.rebuilt,
        }
    }

    /// Closes the live query: its subscription is released at once, any
    /// evaluation the pace still held is dropped, and every later poll
    /// refuses with [`Error::live_closed()`].
    pub fn close(&mut self) {
        self.admitted.release();
        self.changes.cursor.close();
        self.demand.clear();
    }

    /// Narrows the subscription to exactly the fields an evaluation reads:
    /// a commit changing none of them wakes it never.
    fn watch(&mut self) -> Result<(), Error> {
        let core = self.changes.cursor.core().clone();
        let folding = self.admitted.folding();
        let footprint = query::footprint(
            &core,
            &Q::QUERY,
            &self.params,
            self.admitted.serves(&folding),
        )?;
        self.changes.cursor.narrow(footprint)?;
        Ok(())
    }
}

/// How a page orders rows alike under the query's declared keys.
#[derive(Clone, Copy)]
pub(super) enum Ties {
    /// By row handle, as [`crate::SnapshotRead::query`] pages them, for
    /// a consumer that is given the handles.
    Handle,
    /// By what the consumer was already shown, for one that is not.
    Arrival,
}

/// A single refresh borrows the consumer's last disclosure and cursor.
pub(super) struct State<'l> {
    pub(super) params: &'l [QueryParam],
    pub(super) held: &'l mut Option<Held>,
    pub(super) admitted: &'l mut Admitted,
    pub(super) seen: &'l mut Option<Mark>,
    pub(super) ties: Ties,
}

/// Brings `Q`'s admitted rows to the branch's head as the reader observes
/// it: the snapshot it read, the posture it read under, and what `then`
/// made of the query's admission there before the rows moved.
pub(super) fn advance<P, Q: WorthQuery, T>(
    (core, branch, reader): &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
    then: impl FnOnce(&Pinned, &Matcher<'_>, &[QueryParam]) -> Result<T, Error>,
) -> Result<(PinnedSnapshot<P>, DisclosureFingerprint, T), Error> {
    let snapshot = PinnedSnapshot::<P>::head(core, *branch, *reader)?;
    let pinned = snapshot.pinned()?;
    let folding = state.admitted.folding();
    let serves = state.admitted.serves(&folding);
    let matcher = Matcher::reading(pinned, &Q::QUERY, state.params, serves)?;
    let posture = matcher.posture;
    let then = then(pinned, &matcher, state.params)?;
    state
        .admitted
        .update(pinned, &matcher, state.params, state.seen)?;
    Ok((snapshot, posture, then))
}

impl<P, Q> Live<P, Q> {
    /// Ordinary and settled pages observe one cursor transition before
    /// consulting the same pacing rule, including authority-only moves.
    /// Pacing hears only what is fresh, so a change still owed neither
    /// restarts a window nor cuts a backoff short.
    pub(super) fn drive(
        changes: &mut Changes,
        first: bool,
        awaiting: bool,
    ) -> Result<(super::cursor::Wake, worth_query_runtime::PollPlan), Error> {
        changes.cursor.core().require_open()?;
        let wake = changes.cursor.poll()?;
        let fresh = wake.fresh;
        Ok((
            wake,
            plan_poll(first, awaiting && fresh.any(), fresh.any(), fresh.posture()),
        ))
    }
}

impl Changes {
    /// Settles the cursor's debt when a paced page's `answer` told it: a
    /// frame, or an evaluation that found the page unchanged. A change the
    /// pace still holds and a refused evaluation stay owed.
    pub(super) fn settle<R, D>(
        &mut self,
        answer: Result<Frame<R, D>, Error>,
    ) -> Result<Frame<R, D>, Error> {
        match &answer {
            Ok(Frame::Reset(_) | Frame::Delta(_) | Frame::Quiet) => self.cursor.delivered(),
            Ok(Frame::Pending { .. }) | Err(_) => {}
        }
        answer
    }
}
