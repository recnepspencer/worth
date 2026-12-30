//! A screen prepares one worker input through the producer recorder. The
//! current claim owns that evidence independently of memo residency.
use super::{dependencies, Call, Confined, Demanded, Inherited, MemoDisclosure, Reading};
use crate::{disclose::Pinned, memo::Witness, DisclosureFingerprint, Error, Shown, Timestamp};
use std::{
    collections::BTreeSet,
    marker::PhantomData,
    sync::{Arc, Weak},
};
use worth_exec::{CancellationToken, ExecutionStop};
use worth_id::{CommitId, EntityId};
use worth_query_decl::{
    Declares, Entity, EntityRef, NoRefusal, Producer, WorthEntity, WorthProducer,
};
use worth_relational::RecordedReads;
use worth_signal::{
    Completion, GraphValue, Obligation, ObligationPool, ObligationTicket, Serving, Tick,
};

/// A fresh producer whose output supplies all inputs to a screen worker.
/// Read through `reads`, including predicate windows that currently have no
/// matches. The worker computes `Answer` solely from the prepared output.
// v2-guard: law-trait
pub trait DisplayProducer: WorthProducer + Sized {
    type Program: Declares<Producer, Self> + Declares<Entity, Self::Subject>;
    type Subject: WorthEntity;
    type Answer: GraphValue;

    fn read(
        reads: &Confined<'_, Self::Program>,
        subject: EntityRef<Self::Subject>,
    ) -> Result<Self::Output, Error>;
}

/// The single-use completion right for one launch of this producer.
pub struct JobTicket<Q: DisplayProducer>(ObligationTicket, PhantomData<fn(Q) -> Q>);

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
    reads: RecordedReads,
    witnesses: Arc<BTreeSet<Witness>>,
    deadlines: Arc<BTreeSet<EntityId>>,
    until: Option<Timestamp>,
    // No claim means launch failed. Dropping it cancels even an escaped ticket.
    claim: Option<Obligation>,
}

/// One typed question on an exact shown offer. Call [`Self::want`] on
/// each offer before accepting it, and [`Self::withdraw`] on withdrawal.
/// A reply can be read only on the offer to which it was last bound.
pub struct DisplayQuestion<Q: DisplayProducer> {
    pool: ObligationPool<JobEnd<Q::Answer>>,
    current: Option<Question>,
}

impl<Q: DisplayProducer> Default for DisplayQuestion<Q> {
    fn default() -> Self {
        Self {
            pool: ObligationPool::new(None),
            current: None,
        }
    }
}

// The pool has no timer. Authority and deadlines use the Home clock.
const UNTIMED: Tick = Tick::new(0);

impl<Q: DisplayProducer> DisplayQuestion<Q> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start once, carrying running and finished attempts across unchanged
    /// observations. A failed read withdraws the old question.
    pub fn want(
        &mut self,
        shown: &Shown<Q::Program>,
        subject: EntityRef<Q::Subject>,
        start: impl FnOnce(JobTicket<Q>, Q::Output, CancellationToken) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let old = self.current.take();
        let pinned = shown.pin().pinned()?;
        let disclosure = MemoDisclosure::capture(pinned)?;
        if let Some(mut prior) = old {
            if prior.carry(shown, subject.id(), &disclosure)? {
                self.current = Some(prior);
                return Ok(());
            }
            drop(prior);
        }
        super::persisted::reusable(Q::PRODUCER)?;
        let rows = [subject.id()];
        let reading = Reading::for_rows(&[], &rows)
            .with_queries()
            .with_dynamic_reads();
        let work = pinned.core.review_work();
        let mut call = Call::new(&work, Inherited::default(), true);
        call.enter(pinned, Q::PRODUCER, &reading)?;
        let (_, input) = shown.pin().inner.compute(
            Q::PRODUCER,
            &disclosure,
            reading,
            &mut |inner| {
                let reads = Confined::new(inner);
                if !reads.exists(subject)? {
                    return Err(Error::NotFound(subject.id()).into());
                }
                Q::read(&reads, subject).map_err(Demanded::<NoRefusal>::from)
            },
            &mut call,
        )?;
        let evidence = call.evidence.into_inner();
        if evidence.incomplete {
            return Err(Error::ObservationUnavailable);
        }
        let deadlines = evidence.deadline_rows;
        let until = deadline(shown, &deadlines)?;
        bind(pinned, &evidence.witnesses, &deadlines)?;
        let (claim, ticket, stop) = self
            .pool
            .ask(UNTIMED)
            .map_err(worth_relational::Error::Signal)?;
        let question = self.current.insert(Question {
            subject: subject.id(),
            core: Arc::downgrade(&pinned.core),
            posture: disclosure.posture,
            view: Arc::downgrade(&shown.pin().inner.pinned),
            from: pinned.commit(),
            reads: evidence.session.finish(),
            witnesses: evidence.witnesses,
            deadlines,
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

    pub fn finish(&mut self, ticket: JobTicket<Q>, end: JobEnd<Q::Answer>) -> Result<(), Error> {
        Ok(self
            .pool
            .complete(UNTIMED, ticket.0, Completion::Succeeded(end))
            .map_err(worth_relational::Error::Signal)?)
    }

    /// A different offer, lost authority or an expired deadline cannot
    /// release the worker's result, even before the next display poll.
    pub fn standing(
        &self,
        shown: &Shown<Q::Program>,
    ) -> Result<Option<JobStanding<'_, Q::Answer>>, Error> {
        let Some(q) = &self.current else {
            return Ok(None);
        };
        let pinned = shown.pin().pinned()?;
        let same = q.view.ptr_eq(&Arc::downgrade(&shown.pin().inner.pinned));
        let held = DisclosureFingerprint::from(pinned.origin().posture()?) == q.posture;
        let released = match release(pinned, q.until) {
            Ok(()) => true,
            Err(Error::ReleaseUnavailable) => false,
            Err(error) => return Err(error),
        };
        if !crate::kernel::can_serve(same, held, released) {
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
        if !crate::kernel::same_question(
            subject == self.subject,
            self.core.ptr_eq(&Arc::downgrade(&pinned.core)),
            self.posture == disclosure.posture,
        ) {
            return Ok(false);
        }
        let unchanged = dependencies::unmoved(pinned, disclosure, self.from, &self.reads)?;
        let until = deadline(shown, &self.deadlines)?;
        if !crate::kernel::can_carry(unchanged, until == self.until) {
            return Ok(false);
        }
        bind(pinned, &self.witnesses, &self.deadlines)?;
        self.view = Arc::downgrade(&shown.pin().inner.pinned);
        self.from = pinned.commit();
        Ok(true)
    }
}

// A sibling's deadline must not restart this question. Validation must
// not arm an offer with rows left behind by a changed predicate either.
fn deadline<P>(shown: &Shown<P>, rows: &BTreeSet<EntityId>) -> Result<Option<Timestamp>, Error> {
    let selected = shown.pin().pinned()?.origin().for_display(shown.as_of());
    selected.collect_selected(rows.iter().copied())?;
    Ok(selected.next_deadline()?)
}

// Install the producer's witness obligations on the offer itself so
// acceptance and later releases observe changes in witness visibility.
// Arm its deadlines without judging them. Refusing an expired offer here
// would keep the caller from `accept`, which alone renews the display.
fn bind(
    pinned: &Pinned,
    witnesses: &BTreeSet<Witness>,
    rows: &BTreeSet<EntityId>,
) -> Result<(), Error> {
    let origin = pinned.origin();
    let read = super::evidence::witnesses(
        witnesses
            .iter()
            .map(|w| (w.entity, w.scope, (w.needed.0, &w.needed.1[..]))),
    )
    .ok_or(Error::ReleaseUnavailable)?;
    if !origin.rely_on_witnesses(read)? {
        return Err(Error::ReleaseUnavailable);
    }
    origin.collect_selected(rows.iter().copied())?;
    release(pinned, None)
}

fn release(pinned: &Pinned, until: Option<Timestamp>) -> Result<(), Error> {
    let fence = worth_home::ReleaseFence::Memo {
        observed: &[],
        cached: &[pinned.origin()],
    };
    pinned.core.release_after(fence, until, || Ok(()))
}
