//! A screen asks an installed question for one worker's input. The current
//! claim owns that answer's evidence independently of memo residency.
use super::dependencies::{self, Compared};
use super::engine::{self, Mode, Settled};
use super::{asking, disclosure, MemoDisclosure, Pinned};
use crate::{home::DisclosureFingerprint, Error, Shown};
use std::{
    collections::BTreeSet,
    marker::PhantomData,
    sync::{Arc, Weak},
};
use worth_exec::{CancellationToken, ExecutionStop};
use worth_id::{CommitId, EntityId};
use worth_query_decl::lowering::{
    Declares, Entity, Producer, QuestionSpec, WorthEntity, WorthProducer,
};
use worth_query_decl::{EntityRef, Reply, Timestamp};
use worth_query_runtime::Cached;
use worth_signal::{Completion, Obligation, ObligationPool, ObligationTicket, Serving, Tick};

/// The single-use completion right for one launch of a display question.
pub struct JobTicket<P, Q: WorthProducer, A = <Q as WorthProducer>::Output>(
    ObligationTicket,
    PhantomData<fn(P, Q) -> A>,
);

#[derive(Clone, Debug, PartialEq)]
pub enum JobEnd<V> {
    Answered(V),
    Stopped(ExecutionStop),
    Failed,
}

#[derive(Debug, PartialEq)]
pub enum JobStanding<'a, V> {
    Running,
    Answered(&'a V),
    Stopped(ExecutionStop),
    Failed,
}

struct Question {
    subject: EntityId,
    core: Weak<crate::home::Core>,
    posture: DisclosureFingerprint,
    view: Weak<Pinned>,
    from: CommitId,
    /// The answer that prepared the worker, resting on what it was given at
    /// `from`.
    input: Arc<Cached>,
    until: Option<Timestamp>,
    // No claim means launch failed. Dropping it cancels even an escaped ticket.
    claim: Option<Obligation>,
}

/// One typed question on an exact shown offer. Call [`Self::want`] on
/// each offer before accepting it, and [`Self::withdraw`] on withdrawal.
/// A reply can be read only on the offer to which it was last bound.
pub struct DisplayQuestion<
    P,
    Q: WorthProducer,
    A: Clone + PartialEq + Send + Sync = <Q as WorthProducer>::Output,
> {
    pool: ObligationPool<JobEnd<A>>,
    current: Option<Question>,
    _marker: PhantomData<fn(P, Q)>,
}

impl<P, Q: WorthProducer, A: Clone + PartialEq + Send + Sync> Default for DisplayQuestion<P, Q, A> {
    fn default() -> Self {
        Self {
            pool: ObligationPool::new(None),
            current: None,
            _marker: PhantomData,
        }
    }
}

// The pool has no timer. Authority and deadlines use the Home clock.
const UNTIMED: Tick = Tick::new(0);

impl<P, S, Q, A> DisplayQuestion<P, Q, A>
where
    S: WorthEntity,
    Q: QuestionSpec<Question = EntityRef<S>> + Sized,
    P: Declares<Producer, Q> + Declares<Entity, S>,
    A: Clone + PartialEq + Send + Sync,
{
    pub fn new() -> Self {
        Self::default()
    }

    /// Start once, carrying running and finished attempts across unchanged
    /// observations. A failed read withdraws the old question.
    pub fn want(
        &mut self,
        shown: &Shown<P>,
        subject: EntityRef<S>,
        start: impl FnOnce(JobTicket<P, Q, A>, Q::Output, CancellationToken) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let old = self.current.take();
        let pinned = shown.pin().pinned()?;
        let held = &shown.pin().inner.pinned;
        let disclosure = MemoDisclosure::capture(pinned)?;
        if let Some(mut prior) = old {
            if prior.carry(shown, subject.id(), &disclosure)? {
                self.current = Some(prior);
                return Ok(());
            }
            drop(prior);
        }
        super::persisted::reusable(Q::PRODUCER)?;
        // Read through the offer itself, which then answers for the row.
        if !pinned.origin().exists(subject.id())? {
            return Err(Error::not_found_entity(subject.id()));
        }
        let work = pinned.core.admission_work();
        let question = asking::encoded::<Q>(&subject)?;
        let settled = engine::answer(held, &work, &question, Mode::Ask)?;
        let cached = covered(settled)?;
        // A refusal also depends on this answer's witnesses and deadline.
        bind(pinned, &cached)?;
        let input = match asking::decoded::<Q>(&cached.value)? {
            Reply::Answered(input) => input,
            Reply::Declined(_) => {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::QuestionDeclined {
                        recipe: Q::PRODUCER.name(),
                    },
                ));
            }
        };
        let until = deadline(shown, &cached.deadline_sources)?;
        if until.is_some_and(|end| end.is_expired_at(shown.as_of())) {
            return Ok(());
        }
        let (claim, ticket, stop) = self
            .pool
            .ask(UNTIMED)
            .map_err(worth_relational::Error::Signal)?;
        let question = self.current.insert(Question {
            subject: subject.id(),
            core: Arc::downgrade(&pinned.core),
            posture: disclosure.posture,
            view: Arc::downgrade(held),
            from: pinned.commit(),
            input: cached,
            until,
            claim: None,
        });
        start(JobTicket(ticket, PhantomData), input, stop)?;
        question.claim = Some(claim);
        Ok(())
    }

    /// Cancel the current attempt, including a running worker. Call `want`
    /// again to retry a stopped or failed launch.
    pub fn withdraw(&mut self) {
        self.current = None;
    }

    pub fn finish(&mut self, ticket: JobTicket<P, Q, A>, end: JobEnd<A>) -> Result<(), Error> {
        Ok(self
            .pool
            .complete(UNTIMED, ticket.0, Completion::Succeeded(end))
            .map_err(worth_relational::Error::Signal)?)
    }

    /// A different offer, lost authority or an expired deadline cannot
    /// release the worker's result, even before the next display poll.
    pub fn standing(&self, shown: &Shown<P>) -> Result<Option<JobStanding<'_, A>>, Error> {
        let Some(q) = &self.current else {
            return Ok(None);
        };
        let pinned = shown.pin().pinned()?;
        let same = q.view.ptr_eq(&Arc::downgrade(&shown.pin().inner.pinned));
        let held = DisclosureFingerprint::from(pinned.origin().posture()?) == q.posture;
        let released = match release(pinned, q.until) {
            Ok(()) => true,
            Err(ref e)
                if matches!(
                    worth_query_runtime::error_inner(e),
                    worth_query_runtime::ErrorInner::ReleaseUnavailable
                ) =>
            {
                false
            }
            Err(error) => return Err(error),
        };
        if !worth_query_runtime::can_serve(same, held, released) {
            return Ok(None);
        }
        let Some(claim) = &q.claim else {
            return Ok(Some(JobStanding::Failed));
        };
        Ok(Some(
            match self
                .pool
                .serving(claim)
                .map_err(worth_relational::Error::Signal)?
            {
                Serving::Loading => JobStanding::Running,
                Serving::Ready(JobEnd::Answered(v)) => JobStanding::Answered(v),
                Serving::Ready(JobEnd::Stopped(reason)) => JobStanding::Stopped(*reason),
                Serving::Ready(JobEnd::Failed)
                | Serving::Failed
                | Serving::StaleWhileRevalidating(_) => JobStanding::Failed,
            },
        ))
    }
}

impl Question {
    fn carry<P>(
        &mut self,
        shown: &Shown<P>,
        subject: EntityId,
        disclosure: &MemoDisclosure,
    ) -> Result<bool, Error> {
        let pinned = shown.pin().pinned()?;
        if !worth_query_runtime::same_question(
            subject == self.subject,
            self.core.ptr_eq(&Arc::downgrade(&pinned.core)),
            self.posture == disclosure.posture,
        ) {
            return Ok(false);
        }
        let held = &shown.pin().inner.pinned;
        let reads = &self.input.reads;
        let (unchanged, input) = match dependencies::unmoved(pinned, disclosure, self.from, reads)?
        {
            Compared::Moved => (false, self.input.clone()),
            Compared::Same => (true, self.input.clone()),
            Compared::Asks => {
                let work = pinned.core.admission_work();
                match engine::given(held, &work, reads, Mode::Ask)? {
                    Some(given) => {
                        let input = given.answers.under(&self.input, disclosure.commit());
                        (true, Arc::new(input))
                    }
                    None => (false, self.input.clone()),
                }
            }
        };
        let until = deadline(shown, &input.deadline_sources)?;
        let shown_still = pinned.origin().exists(subject)?;
        if until.is_some_and(|end| end.is_expired_at(shown.as_of()))
            || !worth_query_runtime::can_carry(unchanged && shown_still, until == self.until)
        {
            return Ok(false);
        }
        bind(pinned, &input)?;
        self.input = input;
        self.view = Arc::downgrade(held);
        self.from = pinned.commit();
        Ok(true)
    }
}

/// An answer whose evidence is complete, so a later display can tell when
/// it stops holding.
fn covered(settled: Settled) -> Result<Arc<Cached>, Error> {
    match settled.covered {
        true => Ok(settled.cached),
        false => Err(Error::observation_unavailable()),
    }
}

// A sibling's deadline must not restart this question. Validation must
// not arm an offer with rows left behind by a changed predicate either.
fn deadline<P>(
    shown: &Shown<P>,
    rows: &BTreeSet<worth_relational::MemoDeadline>,
) -> Result<Option<Timestamp>, Error> {
    let selected = shown.pin().pinned()?.origin().for_display(shown.as_of());
    selected.collect_deadlines(rows)?;
    Ok(selected.valid_until()?)
}

// Install the recipe's witness obligations on the offer itself so
// acceptance and later releases observe changes in witness visibility.
// Arm its deadlines without judging them. Refusing an expired offer here
// would keep the caller from `accept`, which alone renews the display.
pub(super) fn bind(pinned: &Pinned, input: &Cached) -> Result<(), Error> {
    let origin = pinned.origin();
    let read = disclosure::witnesses(&input.witnesses).ok_or(Error::release_unavailable())?;
    if !origin.rely_on_witnesses(read)? {
        return Err(Error::release_unavailable());
    }
    origin.collect_deadlines(&input.deadline_sources)?;
    release(pinned, None)
}

fn release(pinned: &Pinned, until: Option<Timestamp>) -> Result<(), Error> {
    let fence = worth_home::ReleaseFence::Memo {
        observed: &[],
        cached: &[pinned.origin()],
    };
    pinned.core.release_after(fence, until, || Ok(()))
}
