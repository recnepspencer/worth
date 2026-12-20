//! Explicit write-through for the home operator, through its narrow
//! [`MemoWriter`]. One spine memo row per
//! recipe, audience and footprint stores the full binding, the commit it
//! was computed at and the typed output. The resident clock is disposable:
//! after a restart, advance from that saved commit by the same disclosed
//! diff as a resident reading. If it cannot be checked, recompute.

use std::marker::PhantomData;
use std::sync::{Arc, Weak};

use worth_id::{CommitId, Derivation, EntityId, SchemaAspectId, SystemTable};
use worth_query_decl::{
    decode_atomic, Declares, Evaluation, Producer, ProducerDecl, WorthProducer,
};
use worth_value::{InlineBytes, Value};

use super::{
    changed_since, footprint, recipe, Confined, MemoDisclosure, PinnedSnapshot, Reading, Versions,
};
use crate::disclose::Pinned;
use crate::home::{Core, Home};
use crate::lifecycle::FrontDoorOp;
use crate::memo::{FlightKey, Lookup, MemoStore};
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
}

impl<P> MemoWriter<P> {
    /// Produces a reusable reading on this home's snapshot, persisting
    /// misses across reopen. Ordinary snapshot reads remain read-only.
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
        let core = (self.core.upgrade()).ok_or(worth_relational::Error::HomeClosed)?;
        core.admit(FrontDoorOp::Compute)?;
        let pinned = snapshot.pinned();
        if !Arc::ptr_eq(&core, &pinned.core) {
            return Err(Error::unsupported(
                W::PRODUCER.name(),
                "a memo belongs to the snapshot's home",
            ));
        }
        let slot = Slot::open(pinned, W::PRODUCER, &reading)?;
        if let Some((output, from)) = slot.lookup(pinned, W::PRODUCER, &reading)? {
            let answer = decode_atomic(&output);
            if slot.disclosure.current(pinned)? {
                let answer = answer?;
                super::stats::record(pinned, W::PRODUCER, &slot.disclosure, &reading, Some(from))?;
                return Ok(answer);
            }
        }
        snapshot.produce_memo::<W>(reading, produce, Some(&slot))
    }
}

pub(super) struct Slot {
    id: EntityId,
    binding: [u8; 32],
    recipe: Derivation,
    disclosure: MemoDisclosure,
}

impl Slot {
    fn open(pinned: &Pinned, decl: ProducerDecl, reading: &Reading<'_>) -> Result<Self, Error> {
        if decl.evaluation() != Evaluation::Fresh || decl.requires_fresh_occurrence() {
            return Err(Error::unsupported(
                decl.name(),
                "only reusable fresh readings can be persisted",
            ));
        }
        let disclosure = MemoDisclosure::capture(pinned)?;
        let program = &pinned.core.program;
        let recipe = recipe(decl, reading, disclosure.posture)
            .framed(program.name().as_bytes())
            .u64(u64::from(program.version()))
            .fixed(&disclosure.view.relation_epoch().to_bytes());
        // Constant versions identify the footprint independently of the
        // process-local clock. The saved commit supplies the real versions.
        let base = Versions::fresh(CommitId::from_bytes([0; 32]));
        let binding = footprint(pinned, decl, reading, &base, recipe.clone())?.finish();
        let id = EntityId::new(
            SystemTable::HostRecords.table(),
            digest_u64(&binding),
            digest_u32_after_u64(&binding),
        );
        Ok(Self {
            id,
            binding,
            recipe,
            disclosure,
        })
    }

    fn lookup(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
    ) -> Result<Option<(Value, CommitId)>, Error> {
        let Some(row) = pinned.core.rel.memo(self.id, OUTPUT)? else {
            return Ok(None);
        };
        let Ok([Value::Bytes(binding), Value::Bytes(at), output]) = <[_; 3]>::try_from(row) else {
            return Ok(None);
        };
        if binding.as_bytes() != self.binding {
            return Ok(None);
        }
        let Ok(bytes) = at.as_bytes().try_into() else {
            return Ok(None);
        };
        let from = CommitId::from_bytes(bytes);
        if pinned.commit() != from {
            let Some(changed) = changed_since(pinned, &self.disclosure, from, reading.relation)?
            else {
                return Ok(None);
            };
            let base = Versions::fresh(from);
            let advanced = base.advanced(pinned.commit(), &changed);
            let key = |versions| {
                footprint(pinned, decl, reading, versions, self.recipe.clone())
                    .map(Derivation::finish)
            };
            if key(&base)? != key(&advanced)? {
                return Ok(None);
            }
        }
        Ok(self.disclosure.current(pinned)?.then_some((output, from)))
    }

    pub(super) fn save(
        &self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
        disclosure: &MemoDisclosure,
        output: &Value,
    ) -> Result<(), Error> {
        if !self.disclosure.same_view(disclosure) {
            return Ok(());
        }
        // A plain snapshot may have led the computation. Elect the writer
        // separately, then validate any intervening save at our own commit.
        loop {
            let claim = MemoStore::acquire(&pinned.core.memo, FlightKey::Save(self.binding))?;
            if self.lookup(pinned, decl, reading)?.is_some() || !self.disclosure.current(pinned)? {
                return Ok(());
            }
            let Lookup::Lead(_writer) = claim else {
                continue;
            };
            let binding = InlineBytes::try_new(self.binding.to_vec())?;
            let at = InlineBytes::try_new(pinned.commit().to_bytes().to_vec())?;
            let row = vec![Value::Bytes(binding), Value::Bytes(at), output.clone()];
            pinned.core.rel.memo_put(self.id, OUTPUT, Some(row))?;
            return Ok(());
        }
    }
}
