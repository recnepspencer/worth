//! Explicit write-through for the home operator, through its narrow
//! [`MemoWriter`]. One spine memo row per
//! recipe, audience and footprint stores the full binding, the branch and
//! commit it was computed at, the declaration that wrote it and the typed
//! output. After a restart, compare every observation against the saved
//! commit before installing a resident graph node. Recompute when the
//! comparison cannot be made.

mod gesture;

use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use worth_id::{CommitId, EntityId, SchemaAspectId, SystemTable};
use worth_query_decl::{Declares, Evaluation, Producer, ProducerDecl, WorthProducer};

use super::{
    dependencies, Call, Confined, Inherited, MemoDisclosure, PinnedSnapshot, ProduceError, Reading,
};
use crate::disclose::Pinned;
use crate::home::{Core, Home, IsolatedHome};
use crate::memo::stored::{self, Demand, MemoBinding};
use crate::memo::{Cached, FlightKey, Landed, Lookup, MemoStore};
use crate::schema::{digest_u32_after_u64, digest_u64};
use crate::Error;

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);

/// The home operator's leave to persist memo readings on one home, and
/// nothing else: it opens no session, ref, branch or governance door. It
/// does not keep the home open; once the home is dropped or closing, every
/// write is refused as closed.
pub struct MemoWriter<P> {
    pub(super) core: Weak<Core>,
    _program: PhantomData<fn(P) -> P>,
}

impl<P> Clone for MemoWriter<P> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            _program: PhantomData,
        }
    }
}

impl<P> Home<P> {
    /// This home's memo writer, for a producer host that must not hold the
    /// home itself.
    #[inline]
    pub fn memo_writer(&self) -> MemoWriter<P> {
        MemoWriter {
            core: Arc::downgrade(&self.core),
            _program: PhantomData,
        }
    }

    /// [`MemoWriter::produce_persisted`] through this home's own writer.
    #[inline]
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.memo_writer()
            .produce_persisted::<W>(snapshot, reading, produce)
    }

    /// [`MemoWriter::try_produce_persisted`] through this home's own writer.
    #[inline]
    pub fn try_produce_persisted<W: WorthProducer, E>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, ProduceError<E>>
    where
        P: Declares<Producer, W>,
    {
        self.memo_writer()
            .try_produce_persisted::<W, E>(snapshot, reading, produce)
    }
}

impl<P> MemoWriter<P> {
    /// Narrow this writer without extending the home's lifetime.
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(&self) -> MemoWriter<M>
    where
        P: worth_query_decl::Contains<M>,
    {
        MemoWriter {
            core: self.core.clone(),
            _program: PhantomData,
        }
    }

    /// Produces a reusable reading on this home's snapshot, persisting
    /// misses across reopen. Ordinary snapshot reads answer from the same
    /// memos and write none.
    /// Refused as closed once the home is dropped or closing, and refused
    /// for a snapshot of another home.
    #[inline]
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        snapshot
            .inner
            .persist::<W, _>(&self.core, reading, false, |inner| {
                produce(&Confined::new(inner))
            })
    }

    /// Persist only successful outputs. Host refusals take precedence
    /// over domain errors, as in [`PinnedSnapshot::try_produce`].
    #[inline]
    pub fn try_produce_persisted<W: WorthProducer, E>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, ProduceError<E>>
    where
        P: Declares<Producer, W>,
    {
        snapshot
            .inner
            .persist::<W, _>(&self.core, reading, true, |inner| {
                produce(&Confined::new(inner)).map_err(ProduceError::Callback)
            })
    }
}

impl super::PinnedCore {
    fn persist<W: WorthProducer, F: From<Error>>(
        &self,
        home: &Weak<Core>,
        reading: Reading<'_>,
        typed: bool,
        produce: impl FnOnce(super::ConfinedCore<'_>) -> Result<W::Output, F>,
    ) -> Result<W::Output, F> {
        let core = home
            .upgrade()
            .ok_or_else(|| Error::from(worth_relational::Error::HomeClosed))?;
        admit(&core, self.pinned()?, W::PRODUCER)?;
        drop(core);
        self.produce_owned::<W, _>(
            reading,
            produce,
            &mut Call {
                inherited: persisting(),
                typed,
                ..Call::default()
            },
        )
    }
}

fn persisting() -> Inherited {
    Inherited {
        persist: true,
        ..Inherited::default()
    }
}

pub(super) fn admit(core: &Arc<Core>, pinned: &Pinned, decl: ProducerDecl) -> Result<(), Error> {
    core.require_open()?;
    if !Arc::ptr_eq(core, &pinned.core) {
        return Err(Error::unsupported(
            decl.name(),
            "a memo belongs to the snapshot's home",
        ));
    }
    reusable(decl)
}

impl<P> IsolatedHome<P> {
    /// Answers a reusable reading from the memo [`Home::produce_persisted`]
    /// committed for it, under the same disclosure, program and dependency
    /// checks. A miss runs `produce` and keeps its output in memory only:
    /// an isolated home never writes. Refused for a snapshot of another
    /// home.
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        admit(&self.home.core, snapshot.pinned()?, W::PRODUCER)?;
        snapshot.produce::<W>(reading, produce)
    }
}

pub(super) fn reusable(decl: ProducerDecl) -> Result<(), Error> {
    if decl.evaluation() != Evaluation::Fresh || decl.requires_fresh_occurrence() {
        return Err(Error::unsupported(
            decl.name(),
            "only reusable fresh readings can be persisted",
        ));
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Slot {
    pub(super) demand: Demand,
    disclosure: MemoDisclosure,
    adoption: Option<gesture::Destination>,
}

impl Slot {
    pub(super) fn open(
        pinned: &Pinned,
        (decl, identity): (ProducerDecl, [u8; 32]),
        reading: &Reading<'_>,
        disclosure: MemoDisclosure,
    ) -> Result<Self, Error> {
        let demand = Demand {
            identity,
            binding: MemoBinding::new(super::keys::durable(
                pinned,
                decl,
                reading,
                disclosure.posture,
                disclosure.view.relation_epoch(),
            )?),
            producer: decl.name(),
            output: reading.output,
        };
        Ok(Self::of(demand, disclosure))
    }

    pub(super) fn of(demand: Demand, disclosure: MemoDisclosure) -> Self {
        Self {
            demand,
            disclosure,
            adoption: None,
        }
    }

    fn id(&self) -> EntityId {
        let digest = self.demand.binding.as_bytes();
        EntityId::new(
            SystemTable::HostRecords.table(),
            digest_u64(digest),
            digest_u32_after_u64(digest),
        )
    }

    pub(super) fn backed(&self, pinned: &Pinned, cached: &Cached) -> Result<bool, Error> {
        let backing = &pinned.core.memo.lock()?.backing;
        Ok(backing.covers(self.demand.binding, cached, pinned.commit()))
    }

    /// Whether the slot needs no save of `cached`.
    pub(super) fn holds(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        cached: &Cached,
    ) -> Result<bool, Error> {
        Ok(self.backed(pinned, cached)? || self.superseding(pinned, decl, cached)?.is_some())
    }

    pub(super) fn lookup(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
    ) -> Result<Option<Cached>, Error> {
        let revision = pinned.core.memo.lock()?.backing.revision;
        let Some(cached) = self.row(pinned, decl, None)? else {
            return Ok(None);
        };
        let valid = self.stands(pinned, &cached)?;
        if valid && !pinned.is_attempt() {
            let mut memo = pinned.core.memo.lock()?;
            // A concurrent replacement or retirement can invalidate a
            // confirmation between reading the row and checking its inputs.
            if memo.backing.revision == revision {
                memo.backing.confirm(self.demand.binding, &cached, None);
            }
        }
        Ok(valid.then_some(cached))
    }

    /// Read a slot, optionally requiring the frame whose cost was recorded.
    pub(super) fn row(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        offer: Option<&stored::GestureOffer>,
    ) -> Result<Option<Cached>, Error> {
        let program = &pinned.core.program;
        pinned.core.readings.lock()?.durable_lookups += 1;
        stored::decode(
            &pinned.core.rel,
            (self.id(), OUTPUT),
            program,
            self.demand,
            offer,
            (
                stored::generation(program, decl, pinned.core.config.query.default_page_size),
                stored::stamp(decl),
            ),
        )
    }

    fn stands(&self, pinned: &Pinned, cached: &Cached) -> Result<bool, Error> {
        Ok(dependencies::durable(pinned, &self.disclosure, cached)?
            && self.disclosure.current(pinned)?)
    }

    /// The commit of the row that makes a save from `pinned` needless: one
    /// equal to what `pinned` reads, or one in its branch's history that
    /// `pinned` is behind, or was undone from.
    fn superseding(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        save: &Cached,
    ) -> Result<Option<CommitId>, Error> {
        let retirement = pinned.core.memo.lock()?.backing.retirement;
        let Some(cached) = self.row(pinned, decl, None)? else {
            return Ok(None);
        };
        let stands = cached.direct.is_none() && self.stands(pinned, &cached)?;
        let keep = stands
            || (pinned.core)
                .try_open_view(pinned.branch(), pinned.reader, None)?
                .map(|head| head.view.outranks(cached.from, pinned.commit()))
                .transpose()?
                .unwrap_or(false);
        if keep {
            let mut memo = pinned.core.memo.lock()?;
            if memo.backing.retirement == retirement {
                // Outranking alone settles this pin, never another head.
                memo.backing.confirm(
                    self.demand.binding,
                    save,
                    (!stands).then_some(pinned.commit()),
                );
            }
        }
        Ok(keep.then_some(cached.from))
    }
}

/// The rows a released reading writes, in binding order: two batches that
/// share slots claim them in the same order, so neither waits on the other.
#[derive(Default)]
pub(super) struct Saves(std::collections::BTreeMap<MemoBinding, Save>);

struct Save {
    slot: Slot,
    decl: ProducerDecl,
    cached: Arc<Cached>,
}

impl Saves {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    pub(super) fn stage(
        &mut self,
        slot: Slot,
        decl: ProducerDecl,
        disclosure: &MemoDisclosure,
        cached: Arc<Cached>,
    ) {
        if slot.disclosure.same_view(disclosure) {
            let binding = slot.demand.binding;
            self.0.insert(binding, Save { slot, decl, cached });
        }
    }
}

impl Slot {
    /// Writes `saves` as one batch, once no producer callback of the caller
    /// is running. Every claim is held until the batch is written, and a
    /// slot a concurrent writer already filled is left as it is.
    pub(super) fn save(pinned: &Pinned, mut saves: Saves) -> Result<(), Error> {
        let mut claims = Vec::new();
        let mut writes = Vec::new();
        'slots: while let Some((binding, save)) = saves.0.pop_first() {
            let slot = &save.slot;
            let claim = loop {
                match MemoStore::acquire(&pinned.core.memo, FlightKey::Save(binding))? {
                    Lookup::Lead(claim) => break claim,
                    Lookup::Landed(Landed::Saved(at, batch)) if at == pinned.commit() => {
                        // The same atomic write covered these slots too. Do
                        // not fetch their cold payloads to confirm it again.
                        for id in batch.iter() {
                            saves.0.remove(id);
                        }
                        continue 'slots;
                    }
                    Lookup::Landed(_) | Lookup::Retry => {}
                }
            };
            if let Some(at) = slot.superseding(pinned, save.decl, &save.cached)? {
                claim.saved(at, Arc::default());
            } else if slot.disclosure.current(pinned)? {
                let row = stored::encode(
                    (
                        &pinned.core.program,
                        pinned.core.config.query.default_page_size,
                    ),
                    save.decl,
                    (binding, pinned.branch()),
                    (pinned.commit(), &save.cached),
                    slot.demand
                        .output
                        .map(|out| (slot.disclosure.posture.bytes(), out)),
                )?;
                writes.push((slot.id(), Some(row)));
                claims.push((claim, binding, save));
            } else {
                return Err(Error::ReleaseUnavailable);
            }
        }
        if !writes.is_empty() {
            let retirement = pinned.core.memo.lock()?.backing.retirement;
            pinned.core.rel.memo_put_batch(OUTPUT, &writes)?;
            let mut memo = pinned.core.memo.lock()?;
            for (_, binding, save) in &claims {
                memo.backing.written(*binding, &save.cached, retirement);
                if let Some(slots) = memo.gestures.get_mut(&pinned.branch()) {
                    slots.record(pinned, save);
                }
            }
        }
        let batch: Arc<[_]> = claims.iter().map(|(_, key, _)| *key).collect();
        for (claim, _, _) in claims {
            claim.saved(pinned.commit(), batch.clone());
        }
        Ok(())
    }
}
