//! Explicit write-through for the home operator, through its narrow
//! [`MemoWriter`]. One spine memo row per
//! recipe, audience and footprint stores the full binding, the branch and
//! commit it was computed at, the declaration that wrote it and the typed
//! output. The resident clock is disposable: after a restart, advance from
//! that saved commit by the same disclosed diff as a resident reading. If
//! it cannot be checked, recompute.

use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use worth_id::{CommitId, EntityId, SchemaAspectId, SystemTable};
use worth_query_decl::{Declares, Evaluation, Producer, ProducerDecl, WorthProducer};

use super::{
    dependencies,
    keys::{footprint, recipe},
    Call, Confined, Inherited, MemoDisclosure, PinnedSnapshot, ProduceError, Reading, Versions,
};
use crate::disclose::Pinned;
use crate::home::{Core, Home, IsolatedHome};
use crate::lifecycle::FrontDoorOp;
use crate::memo::{stored, Cached, FlightKey, Lookup, MemoStore};
use crate::schema::{digest_u32_after_u64, digest_u64};
use crate::Error;

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);

/// The home operator's leave to persist memo readings on one home, and
/// nothing else: it opens no session, ref, branch or governance door. It
/// does not keep the home open; once the home is dropped or closing, every
/// write is refused as closed.
pub struct MemoWriter<P> {
    core: Weak<Core>,
    _program: PhantomData<fn() -> P>,
}

impl<P> Clone for MemoWriter<P> {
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
    pub fn memo_writer(&self) -> MemoWriter<P> {
        MemoWriter {
            core: Arc::downgrade(&self.core),
            _program: PhantomData,
        }
    }

    /// [`MemoWriter::produce_persisted`] through this home's own writer.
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
    /// Produces a reusable reading on this home's snapshot, persisting
    /// misses across reopen. Ordinary snapshot reads answer from the same
    /// memos and write none.
    /// Refused as closed once the home is dropped or closing, and refused
    /// for a snapshot of another home.
    pub fn produce_persisted<W: WorthProducer>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<Producer, W>,
    {
        self.admit(snapshot, W::PRODUCER)?;
        snapshot.produce_memo::<W, _>(
            reading,
            produce,
            &mut Call {
                inherited: persisting(),
                ..Call::default()
            },
        )
    }

    /// Persist only successful outputs. Host refusals take precedence
    /// over domain errors, as in [`PinnedSnapshot::try_produce`].
    pub fn try_produce_persisted<W: WorthProducer, E>(
        &self,
        snapshot: &PinnedSnapshot<P>,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, E>,
    ) -> Result<W::Output, ProduceError<E>>
    where
        P: Declares<Producer, W>,
    {
        self.admit(snapshot, W::PRODUCER)?;
        snapshot.produce_memo::<W, _>(
            reading,
            |r| produce(r).map_err(ProduceError::Callback),
            &mut Call {
                inherited: persisting(),
                typed: true,
                ..Call::default()
            },
        )
    }

    fn admit(&self, snapshot: &PinnedSnapshot<P>, decl: ProducerDecl) -> Result<(), Error> {
        let core = (self.core.upgrade()).ok_or(worth_relational::Error::HomeClosed)?;
        admit(&core, snapshot.pinned(), decl)
    }
}

fn persisting() -> Inherited {
    Inherited {
        persist: true,
        ..Inherited::default()
    }
}

fn admit(core: &Arc<Core>, pinned: &Pinned, decl: ProducerDecl) -> Result<(), Error> {
    core.admit(FrontDoorOp::Compute)?;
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
        admit(&self.home.core, snapshot.pinned(), W::PRODUCER)?;
        snapshot.produce::<W>(reading, produce)
    }
}

fn reusable(decl: ProducerDecl) -> Result<(), Error> {
    if decl.evaluation() != Evaluation::Fresh || decl.requires_fresh_occurrence() {
        return Err(Error::unsupported(
            decl.name(),
            "only reusable fresh readings can be persisted",
        ));
    }
    Ok(())
}

/// `reading`'s committed memo, if it is still valid on the rows of
/// `disclosure`. Reads the slot and writes nothing, so it needs no leave to
/// persist. A candidate that moves its relation epoch has no memo: landing
/// it would start an epoch nothing was computed at.
pub(super) fn recall(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
    disclosure: &MemoDisclosure,
) -> Result<Option<Cached>, Error> {
    if !disclosure.view.epoch_certified() {
        return Ok(None);
    }
    Slot::open(pinned, decl, reading, disclosure.clone())?.lookup(pinned, decl, reading)
}

#[derive(Clone)]
pub(super) struct Slot {
    id: EntityId,
    binding: [u8; 32],
    pub(super) disclosure: MemoDisclosure,
}

impl Slot {
    pub(super) fn open(
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
        disclosure: MemoDisclosure,
    ) -> Result<Self, Error> {
        reusable(decl)?;
        let program = &pinned.core.program;
        let recipe = recipe(decl, reading, disclosure.posture)
            .framed(program.name().as_bytes())
            .u64(u64::from(program.version()))
            .fixed(&disclosure.view.relation_epoch().to_bytes());
        // Constant versions identify the footprint independently of the
        // process-local clock. The saved commit supplies the real versions.
        let base = Versions::fresh(CommitId::from_bytes([0; 32]));
        let binding = footprint(pinned, decl, reading, &base, recipe)?.finish();
        let id = EntityId::new(
            SystemTable::HostRecords.table(),
            digest_u64(&binding),
            digest_u32_after_u64(&binding),
        );
        Ok(Self {
            id,
            binding,
            disclosure,
        })
    }

    pub(super) fn lookup(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
    ) -> Result<Option<Cached>, Error> {
        let Some(row) = pinned.core.rel.memo(self.id, OUTPUT)? else {
            return Ok(None);
        };
        let Some(cached) = stored::decode(&pinned.core.program, &self.binding, &row) else {
            return Ok(None);
        };
        // Reopening a footprint can cross a revocation. Validate before
        // decoding and again at handoff, as for a resident candidate.
        let valid = dependencies::valid(pinned, &self.disclosure, &cached, Some((decl, reading)))?
            && self.disclosure.current(pinned)?;
        Ok(valid.then_some(cached))
    }
}

/// Save claims are acquired in binding order, never while a producer
/// callback is running. A concurrent writer may have filled any slot.
#[derive(Default)]
pub(super) struct Saves(std::collections::BTreeMap<[u8; 32], Save>);

struct Save {
    slot: Slot,
    decl: ProducerDecl,
    rows: Option<Vec<EntityId>>,
    relation: Option<&'static str>,
    cached: Arc<Cached>,
}

impl Saves {
    pub(super) fn merge(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    pub(super) fn stage(
        &mut self,
        slot: Slot,
        decl: ProducerDecl,
        reading: &Reading<'_>,
        disclosure: &MemoDisclosure,
        cached: Arc<Cached>,
    ) {
        if slot.disclosure.same_view(disclosure) {
            self.0.insert(
                slot.binding,
                Save {
                    slot,
                    decl,
                    rows: reading.named_rows(),
                    relation: reading.relation,
                    cached,
                },
            );
        }
    }
}

impl Slot {
    pub(super) fn save(pinned: &Pinned, saves: Saves) -> Result<(), Error> {
        let mut claims = Vec::new();
        let mut writes = Vec::new();
        for (binding, save) in saves.0 {
            let Save {
                slot,
                decl,
                rows,
                relation,
                cached,
            } = save;
            // Only rows and projection affect the direct dependency check.
            let reading = Reading {
                rows: rows.as_deref(),
                relation,
                ..Reading::for_rows(&[], &[])
            };
            loop {
                let claim = MemoStore::acquire(&pinned.core.memo, FlightKey::Save(binding))?;
                if slot.lookup(pinned, decl, &reading)?.is_some()
                    || !slot.disclosure.current(pinned)?
                {
                    break;
                }
                if let Lookup::Lead(writer) = claim {
                    claims.push(writer);
                    let row = stored::encode(
                        &pinned.core.program,
                        decl,
                        (&binding, pinned.branch()),
                        (pinned.commit(), &cached),
                    )?;
                    writes.push((slot.id, Some(row)));
                    break;
                }
            }
        }
        if !writes.is_empty() {
            pinned.core.rel.memo_put_batch(OUTPUT, &writes)?;
        }
        Ok(())
    }
}
