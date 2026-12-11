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
//! revoked is ever delivered.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{BranchId, EntityId};
use worth_query_decl::{Declares, FieldRef, WorthQuery};
use worth_relational::Reader;
use worth_value::{Timestamp, Value};

use super::admitted::Admitted;
use super::delta::{frame, RowDelta};
use super::fold::FoldTree;
use super::pacer::Pacer;
use super::{Aggregate, Frame, LiveCursor, LiveStats, Pace};
use crate::disclose::Slots;
use crate::home::Core;
use crate::kernel::{admit_page, plan_poll, PageAdmission, PollPlan};
use crate::lifecycle::FrontDoorOp;
use crate::query::{self, Matcher, Paging, QueryPage};
use crate::read::PinnedSnapshot;
use crate::session::Session;
use crate::Error;

/// A live query that folds nothing.
pub enum Unfolded {}

/// A live query that also folds an integer field ([`Live::fold`]).
pub enum Folded {}

/// The frames a live query delivers.
pub type PageFrame<E> = Frame<QueryPage<E>, Vec<RowDelta<E>>>;

/// What the last frame left the consumer holding.
struct Delivered {
    rows: Vec<(EntityId, Slots)>,
    folded: Option<Aggregate>,
}

/// One principal's live view of one declared query on one branch.
pub struct Live<P, Q: WorthQuery, F = Unfolded> {
    pacer: Pacer,
    params: Vec<Option<Value>>,
    delivered: Option<Delivered>,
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
        let mut cursor = LiveCursor::open(&self.core, audience, self.standing())?;
        cursor.narrow(query::footprint(&self.core, &Q::QUERY, None)?)?;
        Ok(Live {
            pacer: Pacer::open(cursor, pace.0)?,
            params: query.into_params()?,
            delivered: None,
            admitted: Admitted::new(None),
            fresh: true,
            retry: false,
            program: PhantomData,
        })
    }
}

impl<P, Q: WorthQuery> Live<P, Q> {
    /// Also folds `field` over every row the query admits, and watches it
    /// from now on; the next poll delivers a `Reset` with the fold as of it
    /// ([`Live::folded`]).
    pub fn fold<const I: u16>(self, field: FieldRef<Q::From, i64, I>) -> Live<P, Q, Folded> {
        let mut live = Live {
            pacer: self.pacer,
            params: self.params,
            delivered: None,
            admitted: Admitted::new(Some(FoldTree::of(field.index()))),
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

impl<P, Q: WorthQuery> Live<P, Q, Folded> {
    /// The fold as of the last frame; `None` before the first.
    pub fn folded(&self) -> Option<Aggregate> {
        self.delivered
            .as_ref()
            .and_then(|delivered| delivered.folded)
    }
}

impl<P, Q: WorthQuery, F> Live<P, Q, F> {
    /// The frame since the last poll, when what the principal observes
    /// changed and the pace lets the re-evaluation through now; the first
    /// poll, and the first after the principal's posture moved, evaluate
    /// at once.
    pub fn poll(&mut self) -> Result<PageFrame<Q::From>, Error> {
        if self.fresh {
            self.watch()?;
        }
        let (moved, posture_moved) = self.pacer.moved()?;
        let (first, retry) = (
            std::mem::take(&mut self.fresh),
            std::mem::take(&mut self.retry),
        );
        let found = match plan_poll(first, retry, moved, posture_moved) {
            PollPlan::Now => self.now()?,
            PollPlan::Paced { changed } => self.step(changed)?,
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

    /// What the live query has cost: every figure counts only what the
    /// principal observes.
    pub fn stats(&self) -> LiveStats {
        let touched = self.admitted.touched();
        LiveStats {
            evaluations: self.pacer.evaluations(),
            wakes_delivered: self.pacer.cursor().wakes(),
            last_rows_touched: touched.rows,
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
    fn now(&mut self) -> Result<Option<PageFrame<Q::From>>, Error> {
        let before = self.pacer.evaluations();
        let mut frame = self.step(false)?;
        if self.pacer.evaluations() > before {
            return Ok(frame);
        }
        let (pacer, mut state) = self.split();
        let audience = pacer.audience();
        pacer.counted(&mut || {
            frame = evaluate::<P, Q>(&audience, &mut state, frame.is_some())?.or(frame.take());
            Ok(())
        })?;
        Ok(frame)
    }

    /// Paces one step; the frame an evaluation it let through found.
    fn step(&mut self, moved: bool) -> Result<Option<PageFrame<Q::From>>, Error> {
        let (pacer, mut state) = self.split();
        let audience = pacer.audience();
        let mut frame = None;
        pacer.step(moved, &mut || {
            frame = evaluate::<P, Q>(&audience, &mut state, frame.is_some())?.or(frame.take());
            Ok(())
        })?;
        Ok(frame)
    }

    /// Narrows the subscription to exactly the fields the query reads, and
    /// the folded one: a commit changing none of them wakes it never.
    fn watch(&mut self) -> Result<(), Error> {
        let core = self.pacer.cursor().core().clone();
        let footprint = query::footprint(&core, &Q::QUERY, self.admitted.folding())?;
        self.pacer.cursor_mut().narrow(footprint)
    }

    fn split(&mut self) -> (&mut Pacer, State<'_>) {
        let state = State {
            params: &self.params,
            delivered: &mut self.delivered,
            admitted: &mut self.admitted,
            retry: &mut self.retry,
        };
        (&mut self.pacer, state)
    }
}

/// What an evaluation reads and leaves behind, borrowed from the handle
/// apart from its pacer.
struct State<'l> {
    params: &'l [Option<Value>],
    delivered: &'l mut Option<Delivered>,
    admitted: &'l mut Admitted,
    retry: &'l mut bool,
}

/// Brings `Q`'s admitted rows to the branch's head as the reader observes
/// it, with the fold when there is one; the frame, unless it repeats what
/// was last evaluated, or the reader's posture moved while it ran: then it
/// is discarded and a retry is owed. When an earlier evaluation of the
/// same poll left a frame the consumer has not been handed
/// (`superseding`), this one replaces it, so it resets to the page.
fn evaluate<P, Q: WorthQuery>(
    (core, branch, reader): &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
    superseding: bool,
) -> Result<Option<PageFrame<Q::From>>, Error> {
    let snapshot = PinnedSnapshot::<P>::head(core, *branch, *reader)?;
    let pinned = snapshot.pinned();
    let (posture, _) = pinned.disclosed()?;
    let folding = state.admitted.folding();
    let matcher = Matcher::reading(pinned, &Q::QUERY, state.params, folding)?;
    let paging = Paging::new(pinned, matcher.decl, state.params)?;
    state
        .admitted
        .update(pinned, (&matcher, &paging), posture)?;
    let page: QueryPage<Q::From> = state.admitted.page(pinned, &paging)?;
    let folded = state.admitted.folded();
    let rows: Vec<(EntityId, Slots)> = (page.rows().iter())
        .map(|row| (row.entity(), row.slots().clone()))
        .collect();
    let held = pinned.posture()? == posture;
    let repeats =
        (state.delivered.as_ref()).is_some_and(|last| last.rows == rows && last.folded == folded);
    match admit_page(held, repeats) {
        PageAdmission::Deliver => {
            let frame = match state.delivered.take().filter(|_| !superseding) {
                Some(last) => frame(&last.rows, &rows, page),
                None => Frame::Reset(page),
            };
            *state.delivered = Some(Delivered { rows, folded });
            Ok(Some(frame))
        }
        PageAdmission::Suppress => Ok(None),
        PageAdmission::Reevaluate => {
            state.admitted.invalidate();
            *state.retry = true;
            Ok(None)
        }
    }
}
