//! A producer runs on a private answer view of the caller's pin. Direct
//! footprints select candidates. Discovered dependencies travel with the
//! output through every cache tier, including coalesced computations.
mod dependencies;
mod dues;
mod dynamic;
mod evidence;
mod failure;
mod fields;
mod footprint;
mod keys;
mod ordered;
mod persisted;
mod predicates;
mod publication;
mod stats;
pub(super) mod trace;

use std::cell::RefCell;
use std::sync::Arc;

use worth_query_decl::{
    decode_atomic, encode_atomic, Declares, Entity, EntityRef, Producer, WorthEntity, WorthProducer,
};

use dues::Dues;
use evidence::{Evidence, MemoDisclosure};
pub use failure::Failure as ProduceError;
pub use footprint::{Confined, Reading};
pub use persisted::MemoWriter;

use super::PinnedSnapshot;
use crate::disclose::Pinned;
use crate::memo::{Cached, Dependency, FlightKey, Landed, Lookup, MemoStore, Versions};
use crate::Error;

/// How many disclosed diffs one page of a comparison buffers. It bounds
/// memory, never how much may have changed.
const DIFF_PAGE: usize = 4096;
const MAX_DEPTH: usize = 16;

/// What a demand inherits from the calls above it. `Sync`, unlike the call
/// itself, so demands on other workers can descend from one parent.
#[derive(Clone, Default)]
struct Inherited {
    persist: bool,
    // A typed ancestor owns publication until its release.
    deferred: bool,
    stack: Vec<[u8; 32]>,
    dues: Dues,
}

#[derive(Default)]
struct Call {
    inherited: Inherited,
    // Only this callback decides how its own read errors are handled.
    typed: bool,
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
        self.call.evidence.borrow_mut().merge(evidence);
        answer
    }

    /// The settled output on an admitted subject, tracked independently
    /// of any declared authored fields.
    pub fn produced<Pr: WorthProducer, E: WorthEntity>(
        &self,
        subject: EntityRef<E>,
    ) -> Result<Option<Pr::Output>, Error>
    where
        P: Declares<Producer, Pr> + Declares<Entity, E>,
    {
        self.call.read(|| {
            self.admit_row(E::ROW_NAME, Some(subject.id()))?;
            let (table, _) = self.snapshot.pinned().core.lowered.produced(Pr::NAME)?;
            if table == subject.id().table() {
                self.call
                    .evidence
                    .borrow_mut()
                    .dependencies
                    .insert(Dependency::Output(Pr::NAME, subject.id()));
            }
            self.snapshot.produced::<Pr, E>(subject)
        })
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
        self.pinned();
        self.produce_memo::<W, _>(reading, produce, &mut Call::default())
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
        let answer = self.produce_memo::<W, _>(reading, produce, &mut call);
        let mut evidence = call.evidence.into_inner();
        if answer.is_err() || evidence.incomplete {
            evidence.pending = publication::Pending::default();
        }
        (answer, evidence.demanded(W::PRODUCER, &reading))
    }

    fn produce_memo<W: WorthProducer, F: From<Error>>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<W::Output, F>
    where
        P: Declares<Producer, W>,
    {
        let decl = keys::fresh_producer(W::PRODUCER)?;
        let pinned = &self.pinned;
        let identity = call.enter(pinned, decl, &reading)?;
        // Nested demands come back through this same root. An unpublished
        // view may answer from a committed memo that its changes leave
        // valid. It never writes one, advances versions or joins a flight.
        if pinned.is_attempt() {
            let disclosure = MemoDisclosure::capture(pinned)?;
            if !decl.requires_fresh_occurrence()
                && let Some(cached) = persisted::recall(pinned, decl, &reading, &disclosure)?
                && disclosure.relying(pinned, &cached)?.is_some()
            {
                pinned.note_recall();
                return Ok(decode_atomic(&cached.value).map_err(Error::from)?);
            }
            return self
                .compute::<W, _>(&disclosure, reading, produce, call)
                .map(|(_, output)| output);
        }
        let due = call.inherited.dues.collect(identity);
        let slot = (call.inherited.persist)
            .then(|| {
                let disclosure = MemoDisclosure::capture(pinned)?;
                persisted::Slot::open(pinned, decl, &reading, disclosure)
            })
            .transpose()?;
        if due.is_none()
            && let Some(slot) = &slot
            && let Some(cached) = slot.lookup(pinned, decl, &reading)?
        {
            let answer = decode_atomic(&cached.value);
            if slot.disclosure.current(pinned)?
                && let Some(view) = slot.disclosure.relying(pinned, &cached)?
            {
                call.evidence.get_mut().hit(&cached, view);
                call.inherited.dues.found(identity, cached.publication);
                stats::record(pinned, decl, &slot.disclosure, &reading, Some(cached.from))?;
                return answer.map_err(Error::from).map_err(F::from);
            }
        }
        let memo = &pinned.core.memo;
        let mut refreshed = false;
        let (disclosure, publication) = loop {
            let (key, disclosure) = keys::memo_key(pinned, decl, &reading)?;
            let lookup = (due.is_none() && !decl.requires_fresh_occurrence())
                .then(|| MemoStore::acquire(memo, FlightKey::Produce(key)))
                .transpose()?;
            if disclosure.current(pinned)? {
                let mut promote = false;
                let cached = match lookup {
                    Some(Lookup::Resident(value) | Lookup::Landed(Landed::Value(value))) => value,
                    Some(Lookup::Retry | Lookup::Landed(Landed::Saved(_))) => continue,
                    Some(Lookup::Lead(leader)) => {
                        // A persisting call already missed its slot above.
                        let durable = match &slot {
                            Some(_) => None,
                            None => persisted::recall(pinned, decl, &reading, &disclosure)?,
                        };
                        match durable {
                            Some(cached) => {
                                promote = call.inherited.deferred;
                                leader.recalled(Arc::new(cached), !call.inherited.deferred)
                            }
                            None => break (disclosure, Some((key, Some(leader)))),
                        }
                    }
                    None => break (disclosure, Some((key, None))),
                };
                if !dependencies::valid(pinned, &disclosure, &cached, None)? {
                    memo.lock().map_err(Error::from)?.discard(&key, &cached);
                    continue;
                }
                // Computed again for this caller alone: the entry answers
                // every other pin once the witness can be read again.
                let Some(view) = disclosure.relying(pinned, &cached)? else {
                    break (MemoDisclosure::capture(pinned)?, None);
                };
                let answer = decode_atomic(&cached.value);
                if disclosure.current(pinned)? {
                    let pending = &mut call.evidence.get_mut().pending;
                    if promote && answer.is_ok() {
                        pending.resident.insert(key, cached.clone());
                    }
                    if let (Some(slot), Ok(_)) = (slot.as_ref(), &answer)
                        && !disclosure.fenced_by_another()
                    {
                        pending.saves.stage(
                            slot.clone(),
                            decl,
                            &reading,
                            &disclosure,
                            cached.clone(),
                        );
                        if !call.inherited.deferred {
                            persisted::Slot::save(pinned, std::mem::take(&mut pending.saves))?;
                            if !disclosure.current(pinned)? {
                                continue;
                            }
                        }
                    }
                    call.evidence.get_mut().hit(&cached, view);
                    call.inherited.dues.found(identity, cached.publication);
                    memo.lock().map_err(Error::from)?.validated_hit();
                    stats::record(pinned, decl, &disclosure, &reading, Some(cached.from))?;
                    return answer.map_err(Error::from).map_err(F::from);
                }
            }
            if refreshed {
                break (MemoDisclosure::capture(pinned)?, None);
            }
            refreshed = true;
        };
        stats::record(pinned, decl, &disclosure, &reading, None)?;
        let (value, output) = self.compute::<W, _>(&disclosure, reading, produce, call)?;
        let evidence = call.evidence.get_mut();
        if let Some((key, leader)) = publication
            && !evidence.incomplete
        {
            // Only what is published can be found again without paying.
            let publication = memo.lock().map_err(Error::from)?.touch();
            evidence
                .pending
                .charges
                .push(((identity, publication), due));
            let cached = Arc::new(Cached {
                publication: Some(publication),
                from: pinned.commit(),
                value,
                dependencies: evidence.dependencies.clone(),
                inputs: evidence.inputs.clone(),
            });
            if let Some(slot) = slot {
                evidence
                    .pending
                    .saves
                    .stage(slot, decl, &reading, &disclosure, cached.clone());
            }
            if call.inherited.deferred {
                evidence.pending.resident.insert(key, cached);
                return Ok(output);
            }
            let mut pending = std::mem::take(&mut evidence.pending);
            if call.inherited.persist {
                if let Err(error) =
                    persisted::Slot::save(pinned, std::mem::take(&mut pending.saves))
                {
                    evidence.incomplete = true;
                    return Err(error.into());
                }
                evidence.release(pinned)?;
            }
            let children = pending.released(&call.inherited.dues);
            match leader {
                Some(leader) => leader.publish(cached, children),
                None => {
                    let mut store = memo.lock().map_err(Error::from)?;
                    for (child, value) in children {
                        store.record(child, value);
                    }
                    store.record(key, cached);
                }
            }
        }
        Ok(output)
    }

    fn compute<W: WorthProducer, F: From<Error>>(
        &self,
        disclosure: &MemoDisclosure,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<(worth_value::Value, W::Output), F> {
        let decl = W::PRODUCER;
        let pinned = &self.pinned;
        let snapshot = Self {
            pinned: Arc::new(pinned.for_producer(disclosure.posture, &disclosure.view)),
            program: self.program,
        };
        #[cfg(debug_assertions)]
        let scope = pinned.core.lowered.settlement.enter();
        let rows = reading.named_rows();
        let produced = produce(&Confined {
            root: self,
            call,
            snapshot: &snapshot,
            reading: decl.name(),
            queries: reading.queries,
            dynamic: reading.dynamic,
            reads: decl.read_set(),
            rows: rows.as_deref(),
            relation: reading.relation,
            fields: decl.memo_footprint().map(|f| f.fields()),
        })
        .and_then(|output| Ok((encode_atomic(&output).map_err(Error::from)?, output)));
        #[cfg(debug_assertions)]
        drop(scope);
        let produced = match call.refusal.take() {
            Some(error) => Err(error.into()),
            None => produced,
        };
        if pinned.is_attempt() {
            // The preview releases the shared observation at callback exit.
            return produced;
        }
        let evidence = call.evidence.get_mut();
        let own = snapshot.pinned().answer_views()?;
        // A still-suspended call unwound inside a caught child panic.
        evidence.incomplete |= call.suspended.get() || own.len() != 1;
        evidence.computed(own);
        evidence.release(pinned)?;
        // A transient posture may still release a freshly computed answer
        // but must never be collapsed into a single cached authority.
        evidence.incomplete |= !disclosure.current(pinned)?;
        produced
    }
}
