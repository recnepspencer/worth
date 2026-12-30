//! A producer runs on a private answer view of the caller's pin. Direct
//! footprints select candidates. Discovered dependencies travel with the
//! output through every cache tier, including coalesced computations.
mod compute;
mod dependencies;
mod dynamic;
mod evidence;
mod failure;
mod fields;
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
pub use footprint::{Confined, Reading};
pub use persisted::MemoWriter;
use persisted::Slot;

use super::PinnedSnapshot;
use crate::disclose::Pinned;
use crate::memo::{Answers, Cached, FlightKey, Landed, Lookup, MemoStore};
use crate::Error;

/// What a demand inherits from the calls above it. `Sync`, unlike the call
/// itself, so demands on other workers can descend from one parent.
#[derive(Clone, Default)]
struct Inherited {
    persist: bool,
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

impl<P> Confined<'_, P> {
    /// Demand a child on this same pin. A persisted computation also
    /// persists its children. Every read contributes to the parent's
    /// validity, including reads behind a refusal the parent handles.
    pub fn produce<Pr, F, T>(&self, reading: Reading<'_>, produce: F) -> Result<T, Error>
    where
        Pr: WorthProducer<Output = T>,
        P: Declares<Producer, Pr>,
        F: FnOnce(&Confined<'_, P>) -> Result<T, Error>,
    {
        self.call
            .read(|| self.child::<Pr, _>(reading, false, produce))
    }

    fn child<W: WorthProducer, F: From<Error>>(
        &self,
        reading: Reading<'_>,
        typed: bool,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
    ) -> Result<W::Output, F>
    where
        P: Declares<Producer, W>,
    {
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
    pub fn produce<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.pinned()?;
        self.produce_owned::<W, _>(reading, produce, &mut Call::default())
    }

    /// Runs one nested demand, with the evidence it leaves its parent even
    /// when it refused.
    fn demand<W: WorthProducer, F: From<Error>>(
        &self,
        inherited: Inherited,
        typed: bool,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
    ) -> (Result<W::Output, F>, Evidence)
    where
        P: Declares<Producer, W>,
    {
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
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<W::Output, F>
    where
        P: Declares<Producer, W>,
    {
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
        produce: Option<impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>>,
        call: &mut Call,
        decode: impl Fn(&Cached) -> Result<T, Error>,
        fresh: fn(W::Output) -> T,
    ) -> Result<Option<T>, F>
    where
        P: Declares<Producer, W>,
    {
        let decl = keys::fresh_producer(W::PRODUCER)?;
        let pinned = &self.pinned;
        let mut reading = reading;
        reading.nested_trace = call.inherited.trace && reading.output.is_none();
        call.inherited.trace |= reading.output.is_some();
        let identity = call.enter(pinned, decl, &reading)?;
        let named = (decl, identity);
        if pinned.is_attempt() {
            // Nested demands come back through this same root.
            return self
                .produce_unpublished::<W, _, _>(named, reading, produce, call, decode, fresh);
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
            // A value memo carries no proof of which deadlines were disclosed.
            // Re-evaluate the whole demand tree on an offer and keep it local.
            if disclosure.view.display_sample().is_some() {
                break (disclosure, None);
            }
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
                    if call.inherited.stack.len() > 1 {
                        call.evidence.get_mut().hit(&cached, view);
                    }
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
        let (value, output) = self.compute::<W, _>(&disclosure, reading, produce, call)?;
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
