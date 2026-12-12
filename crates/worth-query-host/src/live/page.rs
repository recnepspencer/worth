//! A live query: a declared query's first page kept current as the branch
//! moves, as the principal's authority changes, and as its [`Pace`] lets
//! it, paced by worth-signal ([`Pacer`]). Its subscription watches only
//! the fields the query reads, so a commit changing nothing it reads wakes
//! it never. Each evaluation pins the head, disclosed, and brings the rows
//! the query admits up to it ([`Admitted`]): the changed rows alone, or a
//! rebuild. Time is the home's clock, so a manual clock drives every
//! decision; a burst of commits inside one window costs one evaluation,
//! and nothing equal to what was last delivered is delivered again.
//! Nothing is evaluated ahead of the poll that delivers it: the first page
//! at the first poll, and a change of the principal's posture at once,
//! whatever the pace holds back, so nothing decided under authority since
//! revoked is ever delivered. A grouped view ([`Live::group_by`]) is
//! driven the same way and delivers its buckets instead of a page.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use worth_id::{BranchId, EntityId};
use worth_query_decl::{Declares, FieldRef, QueryParam, WorthQuery};
use worth_relational::Reader;
use worth_value::Timestamp;

use super::admitted::Admitted;
use super::delta::{frame, RowDelta};
use super::fold::{Bucket, FoldTree};
use super::pacer::Pacer;
use super::{Aggregate, Foldable, Frame, LiveCursor, LiveStats, Pace};
use crate::disclose::{Pinned, Slots};
use crate::home::{Core, DisclosureFingerprint};
use crate::kernel::{admit_page, plan_poll, PageAdmission, PollPlan};
use crate::lifecycle::FrontDoorOp;
use crate::query::{self, Matcher, Paging, QueryPage, Serves};
use crate::read::PinnedSnapshot;
use crate::session::{LiveId, Session, Watches};
use crate::Error;

/// A live query that folds nothing.
pub enum Unfolded {}

/// A live query that also folds an integer or counter field
/// ([`Live::fold`]).
pub enum Folded {}

/// A live query serving its first page: [`Unfolded`] or [`Folded`].
// v2-guard: law-trait
pub trait Paged: super::sealed::Paged {}

impl Paged for Unfolded {}
impl Paged for Folded {}

/// The frames a live query delivers.
pub type PageFrame<E> = Frame<QueryPage<E>, Vec<RowDelta<E>>>;

/// What the last frame left the consumer holding.
pub(super) enum Held {
    /// A page's rows, with the fold over every row the query admits.
    Page {
        rows: Vec<(EntityId, Slots)>,
        folded: Option<Aggregate>,
    },
    /// Every bucket of a grouped fold that holds a row.
    Groups(BTreeMap<Bucket, Aggregate>),
}

/// One principal's live view of one declared query on one branch.
pub struct Live<P, Q: WorthQuery, F = Unfolded> {
    id: LiveId,
    pacer: Pacer,
    params: Vec<QueryParam>,
    held: Option<Held>,
    admitted: Admitted,
    /// Whether no poll has delivered the first page yet.
    fresh: bool,
    /// Whether the last evaluation was discarded because the posture moved
    /// while it ran, so the next poll evaluates at once.
    retry: bool,
    program: PhantomData<fn() -> (P, Q, F)>,
}

impl<P> Session<P> {
    /// A live view of `query` on the session's branch, re-evaluated under
    /// `pace`; its first poll delivers the current page as `Reset`. It
    /// follows the session onto any branch it later stands on: the first
    /// poll after the move evaluates there at once, and delivers what
    /// differs from the page last delivered.
    pub fn live<Q: WorthQuery>(&self, query: Q, pace: Pace) -> Result<Live<P, Q>, Error>
    where
        P: Declares<Q>,
    {
        self.core.admit(FrontDoorOp::Live)?;
        let audience = (self.branch()?, self.reader());
        Live::open(
            LiveCursor::open(&self.core, audience, self.standing())?,
            &self.watches,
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
        let reader = cursor.reader();
        let params = query.into_params()?;
        let footprint = query::footprint(cursor.core(), &Q::QUERY, &params, Serves::Page(&[]))?;
        let watch = cursor.narrow(footprint)?;
        let id = watches.lock()?.track(reader, watch);
        Ok(Live {
            id,
            pacer: Pacer::open(cursor, pace.0)?,
            params,
            held: None,
            admitted: Admitted::new(true, None),
            fresh: true,
            retry: false,
            program: PhantomData,
        })
    }
}

impl<P, Q: WorthQuery> Live<P, Q> {
    /// Also folds `field`, an integer or a counter, over every row the
    /// query admits, and watches it from now on; the next poll delivers a
    /// `Reset` with the fold as of it ([`Live::folded`]).
    pub fn fold<T: Foldable, const I: u16>(
        self,
        field: FieldRef<Q::From, T, I>,
    ) -> Live<P, Q, Folded> {
        self.refold(true, FoldTree::of(field.index()))
    }

    /// The live query, its page kept when `ranked`, folding by `fold` and
    /// watching what it reads from now on; it starts afresh.
    pub(super) fn refold<G>(self, ranked: bool, fold: FoldTree) -> Live<P, Q, G> {
        let mut live = Live {
            id: self.id,
            pacer: self.pacer,
            params: self.params,
            held: None,
            admitted: Admitted::new(ranked, Some(fold)),
            fresh: true,
            retry: false,
            program: PhantomData,
        };
        // A footprint that cannot be lowered now is refused by the first
        // poll, which narrows again while the query is fresh.
        let _unwatched = live.watch();
        live
    }
}

impl<P, Q: WorthQuery, F: Paged> Live<P, Q, F> {
    /// The frame since the last poll, when what the principal observes
    /// changed and the pace lets the re-evaluation through now; the first
    /// poll, and the first after the principal's posture moved, evaluate
    /// at once.
    pub fn poll(&mut self) -> Result<PageFrame<Q::From>, Error> {
        self.drive(evaluate_page::<P, Q>)
    }
}

impl<P, Q: WorthQuery> Live<P, Q, Folded> {
    /// The fold as of the last frame; `None` before the first.
    pub fn folded(&self) -> Option<Aggregate> {
        match &self.held {
            Some(Held::Page { folded, .. }) => *folded,
            Some(Held::Groups(_)) | None => None,
        }
    }
}

/// One evaluation of a live query: its frame, if any, from the state it
/// left, superseding a frame an earlier evaluation of the poll left.
pub(super) type Evaluate<D> =
    fn(&(Arc<Core>, BranchId, Reader), &mut State<'_>, bool) -> Result<Option<D>, Error>;

impl<P, Q: WorthQuery, F> Live<P, Q, F> {
    /// Polls by `evaluate`: the frame, when what the principal observes
    /// changed and the pace lets the re-evaluation through now; the first
    /// poll, and the first after the principal's posture moved, evaluate
    /// at once.
    pub(super) fn drive<R, D>(
        &mut self,
        evaluate: Evaluate<Frame<R, D>>,
    ) -> Result<Frame<R, D>, Error> {
        if self.fresh {
            self.watch()?;
        }
        let moved = self.pacer.moved()?;
        self.admitted.adopt(&moved);
        let (first, retry) = (
            std::mem::take(&mut self.fresh),
            std::mem::take(&mut self.retry),
        );
        let found = match plan_poll(first, retry, moved.observed, moved.posture) {
            PollPlan::Now => self.now(evaluate)?,
            PollPlan::Paced { changed } => self.step(changed, evaluate)?,
        };
        match found {
            Some(frame) => Ok(frame),
            None if self.retry => Ok(Frame::Pending {
                until: self.pacer.tick()?,
            }),
            None => Ok(match self.pacer.next_wake() {
                Some(until) => Frame::Pending { until },
                None => Frame::Quiet,
            }),
        }
    }

    /// The identifier returned by [`Session::live_impact`] for this handle.
    pub fn id(&self) -> LiveId {
        self.id
    }

    /// Calls `wake` whenever a commit the principal may observe lands on
    /// the branch, or its authority there moves; `wake` should only
    /// schedule a poll.
    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        self.pacer.cursor().on_dirty(wake)
    }

    /// When the principal's authority on the branch next moves with no
    /// commit at all: a live query held idle polls then, and evaluates at
    /// once.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        self.pacer.cursor().next_posture_boundary()
    }

    /// Fence queued output across writes, including a silent readoption
    /// of a posture change through entities the audience cannot observe.
    pub fn delivery(&self) -> Result<super::LiveDelivery, Error> {
        self.pacer.cursor().delivery()
    }

    /// What the live query has cost: every figure counts only what the
    /// principal observes.
    pub fn stats(&self) -> LiveStats {
        let touched = self.admitted.touched();
        LiveStats {
            evaluations: self.pacer.evaluations(),
            wakes_delivered: self.pacer.cursor().wakes(),
            last_rows_touched: touched.rows,
            last_buckets_touched: touched.buckets,
            fold_work: self.admitted.fold_work(),
            used_bulk_rebuild: touched.rebuilt,
        }
    }

    /// Closes the live query: its subscription is released at once, any
    /// evaluation the pace still held is dropped, and every later poll
    /// refuses with [`Error::LiveClosed`].
    pub fn close(&mut self) {
        self.pacer.close();
    }

    /// Evaluates now, whatever the pace holds back, after bringing the
    /// pacing's clock to now; the frame, when something changed. A change
    /// the pace still holds evaluates again when it is let through, and is
    /// delivered only if something changed then.
    fn now<D>(&mut self, evaluate: Evaluate<D>) -> Result<Option<D>, Error> {
        let before = self.pacer.evaluations();
        let mut frame = self.step(false, evaluate)?;
        if self.pacer.evaluations() > before {
            return Ok(frame);
        }
        let (pacer, mut state) = self.split();
        let audience = pacer.audience();
        pacer.counted(&mut || {
            frame = evaluate(&audience, &mut state, frame.is_some())?.or(frame.take());
            Ok(())
        })?;
        Ok(frame)
    }

    /// Paces one step; the frame an evaluation it let through found.
    fn step<D>(&mut self, moved: bool, evaluate: Evaluate<D>) -> Result<Option<D>, Error> {
        let (pacer, mut state) = self.split();
        let audience = pacer.audience();
        let mut frame = None;
        pacer.step(moved, &mut || {
            frame = evaluate(&audience, &mut state, frame.is_some())?.or(frame.take());
            Ok(())
        })?;
        Ok(frame)
    }

    /// Narrows the subscription to exactly the fields an evaluation reads:
    /// a commit changing none of them wakes it never.
    fn watch(&mut self) -> Result<(), Error> {
        let core = self.pacer.cursor().core().clone();
        let folding = self.admitted.folding();
        let footprint = query::footprint(
            &core,
            &Q::QUERY,
            &self.params,
            self.admitted.serves(&folding),
        )?;
        self.pacer.cursor_mut().narrow(footprint)?;
        Ok(())
    }

    fn split(&mut self) -> (&mut Pacer, State<'_>) {
        let state = State {
            params: &self.params,
            held: &mut self.held,
            admitted: &mut self.admitted,
            retry: &mut self.retry,
        };
        (&mut self.pacer, state)
    }
}

/// What an evaluation reads and leaves behind, borrowed from the handle
/// apart from its pacer.
pub(super) struct State<'l> {
    params: &'l [QueryParam],
    pub(super) held: &'l mut Option<Held>,
    pub(super) admitted: &'l mut Admitted,
    pub(super) retry: &'l mut bool,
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
    let pinned = snapshot.pinned();
    let (posture, _) = pinned.disclosed()?;
    let folding = state.admitted.folding();
    let serves = state.admitted.serves(&folding);
    let matcher = Matcher::reading(pinned, &Q::QUERY, state.params, serves)?;
    let then = then(pinned, &matcher, state.params)?;
    // Refusal consumed the wake. Retry even without another commit.
    if let Err(error) = state.admitted.update(pinned, &matcher, posture) {
        *state.retry = true;
        return Err(error);
    }
    Ok((snapshot, posture, then))
}

/// The page `Q` admits at the branch's head as the reader observes it,
/// with the fold when there is one; the frame, unless it repeats what was
/// last evaluated, or the reader's posture moved while it ran: then it is
/// discarded and a retry is owed. When an earlier evaluation of the same
/// poll left a frame the consumer has not been handed (`superseding`),
/// this one replaces it, so it resets to the page.
fn evaluate_page<P, Q: WorthQuery>(
    audience: &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
    superseding: bool,
) -> Result<Option<PageFrame<Q::From>>, Error> {
    let (snapshot, posture, paging) =
        advance::<P, Q, _>(audience, state, |pinned, matcher, params| {
            Paging::new(pinned, matcher.decl, params)
        })?;
    let pinned = snapshot.pinned();
    let page: QueryPage<Q::From> = state.admitted.page(pinned, &paging)?;
    let folded = state.admitted.folded();
    let rows: Vec<(EntityId, Slots)> = (page.rows().iter())
        .map(|row| (row.entity(), row.slots().clone()))
        .collect();
    let held = pinned.posture()? == posture;
    let last = match state.held.take() {
        Some(Held::Page { rows, folded }) => Some((rows, folded)),
        Some(Held::Groups(_)) | None => None,
    };
    let repeats = (last.as_ref()).is_some_and(|last| last.0 == rows && last.1 == folded);
    match admit_page(held, repeats) {
        PageAdmission::Deliver => {
            let frame = match last.filter(|_| !superseding) {
                Some((last, _)) => frame(&last, &rows, page),
                None => Frame::Reset(page),
            };
            *state.held = Some(Held::Page { rows, folded });
            Ok(Some(frame))
        }
        PageAdmission::Suppress => {
            *state.held = last.map(|(rows, folded)| Held::Page { rows, folded });
            Ok(None)
        }
        PageAdmission::Reevaluate => {
            *state.held = last.map(|(rows, folded)| Held::Page { rows, folded });
            state.admitted.invalidate();
            *state.retry = true;
            Ok(None)
        }
    }
}
