//! A live query: a declared query's first page re-evaluated as the branch
//! moves, as the principal's authority changes, and as its [`Pace`] lets
//! it, paced by worth-signal ([`Pacer`]). Each evaluation runs the query
//! through a freshly pinned, disclosed snapshot. Time is the home's clock,
//! so a manual clock drives every decision; a burst of commits inside one
//! window costs one evaluation, and nothing equal to what was last
//! delivered is delivered again. Nothing is evaluated ahead of the poll
//! that delivers it: the first page at the first poll, and a change of the
//! principal's posture at once, whatever the pace holds back, so nothing
//! decided under authority since revoked is ever delivered.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{derive, BranchId, Domain, EntityId};
use worth_query_decl::{Declares, FieldRef, WorthQuery};
use worth_relational::Reader;
use worth_value::{Timestamp, Value};

use super::fold::FoldTree;
use super::pacer::Pacer;
use super::{Aggregate, Frame, LiveCursor, Pace};
use crate::disclose::DisclosedEntity;
use crate::home::Core;
use crate::kernel::{admit_page, plan_poll, PageAdmission, PollPlan};
use crate::lifecycle::FrontDoorOp;
use crate::query::{self, Matcher, QueryCall, QueryPage};
use crate::read::PinnedSnapshot;
use crate::session::Session;
use crate::Error;

/// How one row of a live page changed since the last frame.
#[derive(Clone, Debug)]
pub enum RowDelta<E> {
    /// The row entered the page at position `at` of the page now.
    Enter { at: usize, row: DisclosedEntity<E> },
    /// A row on the page whose disclosed fields changed.
    Update(DisclosedEntity<E>),
    /// The row left the page.
    Leave(EntityId),
}

impl<E> RowDelta<E> {
    /// Applies the delta to the rows the frames before it built: a frame's
    /// deltas applied in turn to the rows of the last `Reset` rebuild the
    /// page it describes.
    pub fn apply(self, rows: &mut Vec<DisclosedEntity<E>>) {
        match self {
            Self::Leave(entity) => rows.retain(|row| row.entity() != entity),
            Self::Enter { at, row } => rows.insert(at.min(rows.len()), row),
            Self::Update(row) => {
                let held = rows.iter_mut().find(|held| held.entity() == row.entity());
                if let Some(held) = held {
                    *held = row;
                }
            }
        }
    }
}

/// A live query that folds nothing.
pub enum Unfolded {}

/// A live query that also folds an integer field ([`Live::fold`]).
pub enum Folded {}

/// The frames a live query delivers.
pub type PageFrame<E> = Frame<QueryPage<E>, Vec<RowDelta<E>>>;

/// What the last frame left the consumer holding.
struct Delivered {
    rows: Vec<(EntityId, [u8; 32])>,
    folded: Option<Aggregate>,
}

/// One principal's live view of one declared query on one branch.
pub struct Live<P, Q: WorthQuery, F = Unfolded> {
    pacer: Pacer,
    params: Vec<Option<Value>>,
    delivered: Option<Delivered>,
    fold: Option<FoldTree>,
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
        let pacer = Pacer::open(
            LiveCursor::open(&self.core, audience, self.standing())?,
            pace.0,
        )?;
        Ok(Live {
            pacer,
            params: query.into_params()?,
            delivered: None,
            fold: None,
            fresh: true,
            retry: false,
            program: PhantomData,
        })
    }
}

impl<P, Q: WorthQuery> Live<P, Q> {
    /// Also folds `field` over every row the query admits; the next poll
    /// delivers a `Reset` with the fold as of it ([`Live::folded`]).
    pub fn fold<const I: u16>(self, field: FieldRef<Q::From, i64, I>) -> Live<P, Q, Folded> {
        Live {
            pacer: self.pacer,
            params: self.params,
            delivered: None,
            fold: Some(FoldTree::of(field.index())),
            fresh: true,
            retry: false,
            program: PhantomData,
        }
    }
}

impl<P, Q: WorthQuery> Live<P, Q, Folded> {
    /// The fold as of the last frame; `None` before the first.
    pub fn folded(&self) -> Option<Aggregate> {
        self.delivered
            .as_ref()
            .and_then(|delivered| delivered.folded)
    }

    /// The work units the last evaluation spent folding: one per tree node
    /// it re-reduced, so one over `k` changed rows of `N` spends
    /// `O(k log N)`.
    pub fn fold_work(&self) -> u64 {
        self.fold.as_ref().map_or(0, FoldTree::work)
    }
}

impl<P, Q: WorthQuery, F> Live<P, Q, F> {
    /// The frame since the last poll, when what the principal observes
    /// changed and the pace lets the re-evaluation through now; the first
    /// poll, and the first after the principal's posture moved, evaluate
    /// at once.
    pub fn poll(&mut self) -> Result<PageFrame<Q::From>, Error> {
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

    /// How many times the query was evaluated.
    pub fn evaluations(&self) -> u64 {
        self.pacer.evaluations()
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

    fn split(&mut self) -> (&mut Pacer, State<'_>) {
        let state = State {
            params: &self.params,
            delivered: &mut self.delivered,
            fold: &mut self.fold,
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
    fold: &'l mut Option<FoldTree>,
    retry: &'l mut bool,
}

/// Runs `Q` at the branch's head as the reader observes it, with the fold
/// when there is one; the frame, unless it repeats what was last
/// evaluated, or the reader's posture moved while it ran: then it is
/// discarded and a retry is owed. When an earlier evaluation of the same
/// poll left a frame the consumer has not been handed (`superseding`),
/// this one replaces it, so it resets to the page.
fn evaluate<P, Q: WorthQuery>(
    (core, branch, reader): &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
    superseding: bool,
) -> Result<Option<PageFrame<Q::From>>, Error> {
    let snapshot = PinnedSnapshot::<P>::head(core, *branch, *reader)?;
    let pinned = snapshot.pinned();
    let (posture, _) = pinned.disclosed()?;
    let call = QueryCall {
        decl: &Q::QUERY,
        params: state.params.to_vec(),
        after: None,
    };
    let page: QueryPage<Q::From> = query::run(pinned, call)?;
    let folded = match state.fold.as_mut() {
        Some(fold) => {
            let matcher = Matcher::new(pinned, &Q::QUERY, state.params)?;
            Some(fold.update(pinned, &matcher, posture)?)
        }
        None => None,
    };
    let rows: Vec<(EntityId, [u8; 32])> = (page.rows().iter())
        .map(|row| (row.entity(), digest(row)))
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
            if let Some(fold) = state.fold.as_mut() {
                fold.invalidate();
            }
            *state.retry = true;
            Ok(None)
        }
    }
}

/// The frame that brings a consumer holding `last` to `page`: `Reset`
/// when rows both hold changed order; otherwise every row that left, then
/// every row that entered or changed, in the page's order, so applying
/// them in turn rebuilds the page. A fold that moved with no row changing
/// delivers an empty `Delta`.
fn frame<E>(
    last: &[(EntityId, [u8; 32])],
    now: &[(EntityId, [u8; 32])],
    page: QueryPage<E>,
) -> PageFrame<E> {
    let before: BTreeMap<EntityId, [u8; 32]> = last.iter().copied().collect();
    let after: BTreeMap<EntityId, [u8; 32]> = now.iter().copied().collect();
    let kept = |rows: &[(EntityId, [u8; 32])], other: &BTreeMap<EntityId, [u8; 32]>| {
        (rows.iter())
            .filter(|(entity, _)| other.contains_key(entity))
            .map(|(entity, _)| *entity)
            .collect::<Vec<_>>()
    };
    if kept(last, &after) != kept(now, &before) {
        return Frame::Reset(page);
    }
    let mut deltas: Vec<RowDelta<E>> = (last.iter())
        .filter(|(entity, _)| !after.contains_key(entity))
        .map(|(entity, _)| RowDelta::Leave(*entity))
        .collect();
    for (at, (row, (_, digest))) in page.into_rows().into_iter().zip(now).enumerate() {
        match before.get(&row.entity()) {
            None => deltas.push(RowDelta::Enter { at, row }),
            Some(seen) if seen != digest => deltas.push(RowDelta::Update(row)),
            Some(_) => {}
        }
    }
    Frame::Delta(deltas)
}

/// The digest of what one row of a page discloses.
fn digest<E>(row: &DisclosedEntity<E>) -> [u8; 32] {
    let bytes = format!("{:?}{:?}", row.entity(), row.slots()).into_bytes();
    derive(Domain::Page, &[bytes.as_slice()])
}
