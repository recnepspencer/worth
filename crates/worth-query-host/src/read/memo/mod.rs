//! A producer runs on a private answer view of the caller's pin. Direct
//! footprints select candidates. Discovered dependencies travel with the
//! output through every cache tier, including coalesced computations.
mod answer;
pub(crate) use answer::{column_of, inspect as inspect_answer, Asking};
pub use answer::{AnswerQuestion, CurrentAnswer, RetiredAnswer, Standing};
mod answer_line;
mod approved_case;
pub use approved_case::{AnswerRef, CaseOutput};
mod asked;
mod compute;
mod dependencies;
mod display;
pub use display::{DisplayProducer, DisplayQuestion, JobEnd, JobStanding, JobTicket};
mod dynamic;
mod evidence;
mod failure;
mod fields;
mod fold;
mod footprint;
mod keys;
mod names;
mod neighbours;
mod nested;
mod ordered;
mod persisted;
mod predicates;
mod prepared;
pub use prepared::PreparedOrdered;
mod previewed;
mod publication;
mod record;
mod stats;
pub(super) mod trace;

use std::cell::RefCell;
use std::sync::Arc;

use worth_exec::Dues;
use worth_query_decl::{decode_atomic, Declares, Producer, WorthProducer};

use evidence::{Evidence, MemoDisclosure};
pub use failure::Failure as ProduceError;
use footprint::ConfinedCore;
pub use footprint::{Confined, Reading};
pub use persisted::MemoWriter;
use persisted::Slot;

use super::{PinnedCore, PinnedSnapshot};
use crate::disclose::Pinned;
use crate::memo::{Answers, Cached, FlightKey, Landed, Lookup, MemoStore};
use crate::Error;

/// What a demand inherits from the calls above it. `Sync`, unlike the call
/// itself, so demands on other workers can descend from one parent.
#[derive(Clone, Default)]
struct Inherited {
    persist: bool,
    // A branch answer needs ordinary field rights from every computation.
    answering: bool,
    trace: bool,
    // A typed ancestor owns publication until its release.
    deferred: bool,
    stack: Vec<[u8; 32]>,
    dues: Dues,
}

#[derive(Default)]
struct Call {
    inherited: Inherited,
    // A typed callback cannot handle a refused read. An untyped one can.
    typed: bool,
    // What overrides the callback's answer. A stop of the request always does.
    refusal: RefCell<Option<Error>>,
    evidence: RefCell<Evidence>,
    suspended: std::cell::Cell<bool>,
}

impl Call {
    /// What this call's own demands inherit.
    fn descend(&self) -> Inherited {
        Inherited {
            deferred: self.inherited.deferred || self.typed,
            ..self.inherited.clone()
        }
    }
}

impl<'a, P> Confined<'a, P> {
    #[inline]
    fn new(inner: ConfinedCore<'a>) -> Self {
        Self {
            inner,
            program: std::marker::PhantomData,
        }
    }

    /// Keep the same footprint, refusal state and evidence for this call.
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(&self) -> Confined<'a, M>
    where
        P: worth_query_decl::Contains<M>,
    {
        Confined::new(self.inner)
    }

    /// Demand a child on this same pin. A persisted computation also
    /// persists its children. Every read contributes to the parent's
    /// validity, including reads behind a refusal the parent handles.
    #[inline]
    pub fn produce<Pr, F, T>(&self, reading: Reading<'_>, produce: F) -> Result<T, Error>
    where
        Pr: WorthProducer<Output = T>,
        P: Declares<Producer, Pr>,
        F: FnOnce(&Confined<'_, P>) -> Result<T, Error>,
    {
        self.inner.call.read(|| {
            self.inner
                .child::<Pr, _>(reading, false, |inner| produce(&Confined::new(inner)))
        })
    }
}
impl ConfinedCore<'_> {
    fn child<W: WorthProducer, F: From<Error>>(
        &self,
        reading: Reading<'_>,
        typed: bool,
        produce: impl FnOnce(ConfinedCore<'_>) -> Result<W::Output, F>,
    ) -> Result<W::Output, F> {
        if self.call.suspended.replace(true) {
            return Err(Error::CyclicProducerDependency.into());
        }
        // An outer Confined cannot supply untracked inputs to its child.
        // Merge even a refused demand before the parent handles it.
        let (answer, evidence) =
            (self.root).demand::<W, _>(self.call.descend(), typed, reading, produce);
        self.call.suspended.set(false);
        self.call
            .evidence
            .borrow_mut()
            .merge(&self.root.pinned, evidence);
        answer
    }
}

impl<P> PinnedSnapshot<P> {
    /// Answer a declared producer on this snapshot. Equivalent callers
    /// share released results. Use [`Confined::produce`] for nested demands.
    #[inline]
    pub fn produce<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.pinned()?;
        self.inner.produce_owned::<W, _>(
            reading,
            |inner| produce(&Confined::new(inner)),
            &mut Call::default(),
        )
    }
}

impl PinnedCore {
    /// Runs one nested demand, with the evidence it leaves its parent even
    /// when it refused.
    fn demand<W: WorthProducer, F: From<Error>>(
        &self,
        inherited: Inherited,
        typed: bool,
        reading: Reading<'_>,
        produce: impl FnOnce(ConfinedCore<'_>) -> Result<W::Output, F>,
    ) -> (Result<W::Output, F>, Evidence) {
        let mut call = Call {
            inherited,
            typed,
            ..Call::default()
        };
        let answer = self.produce_owned::<W, _>(reading, produce, &mut call);
        let mut evidence = call.evidence.into_inner();
        let mut output = reading.output;
        if answer.is_err() || evidence.incomplete {
            evidence.abandon();
            output = None;
        }
        (answer, evidence.demanded(W::PRODUCER, output))
    }

    fn produce_owned<W: WorthProducer, F: From<Error>>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(ConfinedCore<'_>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<W::Output, F> {
        self.produce_memo::<W, _, _>(
            reading,
            Some(produce),
            call,
            |c| Ok(decode_atomic(&c.value)?),
            std::convert::identity,
        )?
        .ok_or_else(|| {
            Error::from(worth_relational::Error::Corrupt("missing memo computation")).into()
        })
    }

    fn produce_memo<W: WorthProducer, F: From<Error>, T>(
        &self,
        reading: Reading<'_>,
        produce: Option<impl FnOnce(ConfinedCore<'_>) -> Result<W::Output, F>>,
        call: &mut Call,
        decode: impl Fn(&Cached) -> Result<T, Error>,
        fresh: fn(W::Output) -> T,
    ) -> Result<Option<T>, F> {
        // Keep the typed callback on the caller's stack. The lookup and
        // publication loop is shared across programs and callback types.
        let mut once = produce;
        let present = once.is_some();
        let mut run = |inner: ConfinedCore<'_>| {
            let f = once.take().ok_or_else(|| {
                Error::from(worth_relational::Error::Corrupt(
                    "memo callback already consumed",
                ))
            })?;
            f(inner)
        };
        self.resolve::<W::Output, F, T>(
            W::PRODUCER,
            reading,
            present.then_some(&mut run),
            call,
            &decode,
            fresh,
        )
    }
}

// A miss consumes the callback once. A prepared probe supplies none.
type Compute<'a, T, F> = dyn FnMut(ConfinedCore<'_>) -> Result<T, F> + 'a;

impl PinnedCore {
    fn resolve<O: worth_query_decl::WorthBinaryValue, F: From<Error>, T>(
        &self,
        decl: worth_query_decl::ProducerDecl,
        reading: Reading<'_>,
        produce: Option<&mut Compute<'_, O, F>>,
        call: &mut Call,
        decode: &dyn Fn(&Cached) -> Result<T, Error>,
        fresh: fn(O) -> T,
    ) -> Result<Option<T>, F> {
        let decl = keys::fresh_producer(decl)?;
        let pinned = &self.pinned;
        let mut reading = reading;
        reading.nested_trace = call.inherited.trace && reading.output.is_none();
        call.inherited.trace |= reading.output.is_some();
        let identity = call.enter(pinned, decl, &reading)?;
        let named = (decl, identity);
        if pinned.is_attempt() {
            // Nested demands come back through this same root.
            return self.produce_unpublished(named, reading, produce, call, decode, fresh);
        }
        let due = call.inherited.dues.collect(identity);
        let slot = (call.inherited.persist)
            .then(|| {
                persisted::reusable(decl)?;
                let disclosure = MemoDisclosure::capture(pinned)?;
                let mut slot = Slot::open(pinned, named, &reading, disclosure)?;
                slot.prepare_adoption(pinned, decl, &reading);
                Ok::<_, Error>(slot)
            })
            .transpose()?;
        pinned
            .core
            .rel
            .track_readings(pinned.branch())
            .map_err(Error::from)?;
        let memo = &pinned.core.memo;
        let mut refreshed = false;
        let (disclosure, publication) = loop {
            let disclosure = MemoDisclosure::capture(pinned)?;
            let key = disclosure.key(identity);
            let below = |cached: &_, from| {
                nested::below(pinned, &disclosure, (slot.as_ref(), decl), cached, from)
            };
            let lookup = (due.is_none() && !decl.requires_fresh_occurrence())
                .then(|| MemoStore::acquire(memo, FlightKey::Produce(key)))
                .transpose()?;
            if disclosure.current(pinned)? {
                let mut promote = false;
                let (cached, view, nested) = match lookup {
                    Some(Lookup::Landed(Landed::Value(value))) => {
                        if value.from != disclosure.commit() {
                            continue;
                        }
                        let view = disclosure.relying(pinned, &value)?;
                        let Some(nested) = below(&value, Answers::new())? else {
                            break (disclosure, Some((key, None)));
                        };
                        (value, view, nested)
                    }
                    Some(Lookup::Retry | Lookup::Landed(Landed::Saved(..))) => continue,
                    Some(Lookup::Lead(leader)) => {
                        if let Some((value, view)) =
                            dependencies::resident(pinned, &disclosure, key)?
                        {
                            let Some(nested) = below(&value, Answers::new())? else {
                                break (disclosure, Some((key, Some(leader))));
                            };
                            (leader.recalled(value, false), view, nested)
                        } else {
                            let own = Slot::open(pinned, named, &reading, disclosure.clone())?;
                            let found = own.lookup(pinned, decl)?.or_else(|| {
                                dependencies::fork(pinned, &disclosure, (key, own.demand))
                            });
                            let Some((mut cached, from)) = found
                                .map(|cached| (cached, Answers::new()))
                                .or_else(|| previewed::adopt(pinned, &disclosure, key))
                            else {
                                break (disclosure, Some((key, Some(leader))));
                            };
                            let view = disclosure.relying(pinned, &cached)?;
                            let stable = view.is_some() && !disclosure.fenced_by_another();
                            if stable {
                                cached.from = disclosure.commit();
                            }
                            let cached = Arc::new(cached);
                            let from = if stable { from } else { Answers::new() };
                            let Some(nested) = below(&cached, from)? else {
                                break (disclosure, Some((key, Some(leader))));
                            };
                            promote = stable && call.inherited.deferred;
                            (leader.recalled(cached, stable && !promote), view, nested)
                        }
                    }
                    None => break (disclosure, Some((key, None))),
                };
                // Computed again for this caller alone: the entry answers
                // every other pin once the witness can be read again.
                let Some(view) = view else {
                    break (MemoDisclosure::capture(pinned)?, None);
                };
                let answer = decode(&cached);
                if disclosure.current(pinned)? {
                    let slot = match slot.as_ref() {
                        Some(slot) if slot.backed(pinned, &cached)? => None,
                        other => other,
                    };
                    let evidence = call.evidence.get_mut();
                    let pending = &mut evidence.pending;
                    let held = !call.inherited.deferred
                        || (!promote && slot.is_none())
                        || pending.reserve(pinned, key, &cached, &mut Default::default())?;
                    if held && promote && answer.is_ok() {
                        pending.resident.insert(key, cached.clone());
                    }
                    let deferred = call.inherited.deferred;
                    let whole =
                        held && nested::stage(pinned, &disclosure, nested, deferred, pending)?;
                    evidence.incomplete |= slot.is_some() && !whole;
                    if let (Some(slot), Ok(_)) = (slot, &answer)
                        && whole
                        && !disclosure.fenced_by_another()
                    {
                        pending
                            .saves
                            .stage(slot.clone(), decl, &disclosure, cached.clone());
                        if !call.inherited.deferred {
                            Slot::save(pinned, std::mem::take(&mut pending.saves))?;
                            if !disclosure.current(pinned)? {
                                continue;
                            }
                        }
                    }
                    if !call.inherited.deferred {
                        let released = std::mem::take(pending).released(&call.inherited.dues);
                        memo.lock().map_err(Error::from)?.record_staged(released);
                    }
                    call.evidence.get_mut().hit(&cached, view)?;
                    call.inherited.dues.found(identity, cached.publication);
                    memo.lock().map_err(Error::from)?.validated_hit();
                    stats::record(pinned, decl, &disclosure, &reading, Some(cached.from))?;
                    return answer.map(Some).map_err(F::from);
                }
            }
            if refreshed {
                break (MemoDisclosure::capture(pinned)?, None);
            }
            refreshed = true;
        };
        let Some(produce) = produce else {
            if let Some((_, Some(leader))) = publication {
                leader.uncount();
            }
            return Ok(None);
        };
        stats::record(pinned, decl, &disclosure, &reading, None)?;
        let (value, output) = self.compute(decl, &disclosure, reading, produce, call)?;
        let evidence = call.evidence.get_mut();
        if let Some((key, leader)) = publication
            && !evidence.incomplete
        {
            // Only what is published can be found again without paying.
            let publication = memo.lock().map_err(Error::from)?.touch();
            let computed = (pinned.commit(), Some(publication));
            let own = Slot::open(pinned, named, &reading, disclosure.clone())?;
            let Some(cached) = evidence.complete(pinned, value, own.demand, computed)? else {
                return Ok(Some(fresh(output)));
            };
            if call.inherited.deferred
                && !evidence
                    .pending
                    .reserve(pinned, key, &cached, &mut evidence.recording)?
            {
                evidence.incomplete = slot.is_some();
                return Ok(Some(fresh(output)));
            }
            evidence
                .pending
                .charges
                .push(((identity, publication), due));
            if let Some(slot) = slot {
                evidence
                    .pending
                    .saves
                    .stage(slot, decl, &disclosure, cached.clone());
            }
            if call.inherited.deferred {
                evidence.pending.resident.insert(key, cached);
                return Ok(Some(fresh(output)));
            }
            let mut pending = std::mem::take(&mut evidence.pending);
            if call.inherited.persist {
                if let Err(error) = Slot::save(pinned, std::mem::take(&mut pending.saves)) {
                    evidence.incomplete = true;
                    return Err(error.into());
                }
                evidence.release(pinned)?;
            }
            let children = pending.released(&call.inherited.dues);
            match leader {
                Some(leader) => {
                    leader.publish(cached, children, std::mem::take(&mut evidence.recording))
                }
                None => {
                    let mut store = memo.lock().map_err(Error::from)?;
                    store.record_staged(children);
                    evidence.recording = Default::default();
                    store.record(key, cached);
                }
            }
        }
        Ok(Some(fresh(output)))
    }
}
