//! Declared producers memoized over one pinned snapshot (tier two). The
//! equivalence contract: an output is reused only under the same recipe
//! (producer, version and output schema), the same inputs and seed, the
//! same disclosure posture, and the same versions of exactly the
//! footprint it may read. Its comparator is digest equality; its
//! invalidation basis is the disclosed row fields that changed since the
//! audience's previous commit, so an edit moves only the readings whose
//! footprint it touched; a producer declaring `memo(Entity::FIELD, ..)`
//! is moved by edits of those fields alone. An observational producer, or one declaring
//! `require_fresh_occurrence`, runs afresh and records its output.

mod footprint;
mod persisted;

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    decode_atomic, encode_atomic, Declares, Evaluation, ProducerDecl, Reproducibility,
    WorthProducer,
};
use worth_relational::ReadView;

pub use footprint::{Confined, Reading};

use super::PinnedSnapshot;
use crate::disclose::Pinned;
use crate::home::DisclosureFingerprint;
use crate::memo::{Cell, FlightKey, Lookup, MemoStore, Versions};
use crate::Error;

/// How many written rows a footprint advance diffs before restarting.
const DIFF_LIMIT: usize = 4096;

impl<P> PinnedSnapshot<P> {
    /// Answers producer `W` for `reading` from the home's memo, or runs
    /// `produce` over this snapshot, confined to the reading's footprint,
    /// and records its output. Whether it reused an output is the home
    /// operator's to learn ([`Home::memo_stats`](crate::Home::memo_stats)),
    /// never the reader's: reuse is no side channel. Concurrent equivalent
    /// readings share a successful output. A captured snapshot must not
    /// introduce cyclic producer dependencies.
    pub fn produce<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<W>,
    {
        self.produce_memo::<W>(reading, produce, None)
    }

    fn produce_memo<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
        slot: Option<&persisted::Slot>,
    ) -> Result<W::Output, Error>
    where
        P: Declares<W>,
    {
        let decl = W::PRODUCER;
        if decl.evaluation() != Evaluation::Fresh {
            return Err(Error::unsupported(
                decl.name(),
                "only a fresh producer reaches the tier-two memo",
            ));
        }
        let pinned = self.pinned();
        let memo = &pinned.core.memo;
        let mut refreshed = false;
        let (output, encoded, disclosure) = loop {
            let (key, disclosure) = memo_key(pinned, decl, &reading)?;
            let lookup = (!decl.requires_fresh_occurrence())
                .then(|| MemoStore::acquire(memo, FlightKey::Produce(key)))
                .transpose()?;
            // Reopening a footprint or waiting for another producer can
            // cross a revocation. Refresh before invoking the FnOnce.
            if !disclosure.current(pinned)? {
                if refreshed {
                    return Err(Error::ReleaseUnavailable);
                }
                refreshed = true;
                continue;
            }
            let leader = match lookup {
                Some(Lookup::Resident(value)) => break (decode_atomic(&value)?, value, disclosure),
                Some(Lookup::Retry) => continue,
                Some(Lookup::Shared(value)) => {
                    memo.lock()?.shared_hit();
                    break (decode_atomic(&value)?, value, disclosure);
                }
                Some(Lookup::Lead(leader)) => Some(leader),
                None => None,
            };
            let output = produce(&Confined {
                snapshot: self,
                reading: decl.name(),
                reads: decl.read_set(),
                rows: reading.rows,
                fields: decl.memo_footprint().map(|footprint| footprint.fields()),
            })?;
            let encoded = Arc::new(encode_atomic(&output)?);
            if !disclosure.current(pinned)? {
                return Err(Error::ReleaseUnavailable);
            }
            match leader {
                Some(leader) => leader.publish(Arc::clone(&encoded)),
                None => memo.lock()?.record(key, Arc::clone(&encoded)),
            }
            break (output, encoded, disclosure);
        };
        if let Some(slot) = slot {
            slot.save(pinned, decl, &reading, &disclosure, &encoded)?;
        }
        if !disclosure.current(pinned)? {
            return Err(Error::ReleaseUnavailable);
        }
        Ok(output)
    }
}

/// A temporary grant can disappear before publication, restoring the
/// original fingerprint. A read under that grant replaces the pin's view.
/// Retaining the original Arc makes that replacement observable even after
/// revocation. View identity is local to this call and never enters the key.
struct MemoDisclosure {
    posture: DisclosureFingerprint,
    view: Arc<ReadView>,
}

impl MemoDisclosure {
    fn capture(pinned: &Pinned) -> Result<Self, Error> {
        let (posture, view) = pinned.disclosed()?;
        Ok(Self { posture, view })
    }

    fn same_view(&self, other: &Self) -> bool {
        self.posture == other.posture && Arc::ptr_eq(&self.view, &other.view)
    }

    fn current(&self, pinned: &Pinned) -> Result<bool, Error> {
        // A cached answer has no per-row evidence. Check its exact view
        // after the release sample, which can itself race a publication.
        Ok(pinned.releases(&self.view)? && self.same_view(&Self::capture(pinned)?))
    }
}

/// The equivalence key and the disclosure under which it was computed.
fn memo_key(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
) -> Result<([u8; 32], MemoDisclosure), Error> {
    let disclosure = MemoDisclosure::capture(pinned)?;
    let audience = (
        disclosure.posture.bytes(),
        pinned.branch(),
        disclosure.view.relation_epoch(),
    );
    let versions = pinned
        .core
        .footprints
        .lock()?
        .at(audience, pinned.commit(), &mut |from| {
            changed_since(pinned, &disclosure, from)
        })?;
    let key = recipe(decl, reading, disclosure.posture);
    Ok((
        footprint(pinned, decl, reading, &versions, key)?.finish(),
        disclosure,
    ))
}

fn recipe(decl: ProducerDecl, reading: &Reading<'_>, posture: DisclosureFingerprint) -> Derivation {
    let output = decl.output();
    let seed = match decl.reproducibility_posture() {
        Reproducibility::Exact | Reproducibility::Observational => 0,
        Reproducibility::Seeded => reading.seed,
    };
    Derivation::new(Domain::Memo)
        .framed(decl.name().as_bytes())
        .u64(u64::from(decl.version()))
        .framed(output.namespace().as_bytes())
        .u64(u64::from(output.version()))
        .u64(output.schema_digest())
        .framed(reading.inputs)
        .u64(seed)
        .fixed(&posture.bytes())
}

/// `key` extended with the versions of the reading's footprint: each row
/// it names, or each entity table its producer reads; under a declared
/// field footprint, only those fields of those rows or tables.
fn footprint(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
    versions: &Versions,
    key: Derivation,
) -> Result<Derivation, Error> {
    if let Some(footprint) = decl.memo_footprint() {
        let mut fields = BTreeSet::new();
        for field in footprint.fields() {
            fields.insert(field_aspect(pinned, field.row(), field.index())?);
        }
        return Ok(match reading.rows {
            Some(rows) => {
                let rows: BTreeSet<EntityId> = rows.iter().copied().collect();
                let cells = (rows.into_iter()).flat_map(|row| {
                    let fields = fields.iter().filter(move |(t, _)| *t == row.table());
                    fields.map(move |&(_, aspect)| (row, aspect))
                });
                cells.fold(key.u64(2), |key, (row, aspect)| {
                    key.fixed(&row.to_le_bytes())
                        .u64(u64::from(aspect.get()))
                        .fixed(&versions.cell(row, aspect).to_bytes())
                })
            }
            None => (fields.into_iter()).fold(key.u64(3), |key, (table, aspect)| {
                key.u64(u64::from(aspect.get()))
                    .fixed(&versions.field(table, aspect).to_bytes())
            }),
        });
    }
    Ok(match reading.rows {
        Some(rows) => {
            let rows: BTreeSet<EntityId> = rows.iter().copied().collect();
            (rows.into_iter()).fold(key.u64(1), |key, row| {
                key.fixed(&row.to_le_bytes())
                    .fixed(&versions.row(row).to_bytes())
            })
        }
        None => {
            let tables: BTreeSet<_> = (decl.read_set().iter())
                .filter_map(|name| pinned.core.program.entity(name))
                .map(|entity| entity.table())
                .collect();
            (tables.into_iter()).fold(key.u64(0), |key, table| {
                key.u64(u64::from(table.get()))
                    .fixed(&versions.table(table).to_bytes())
            })
        }
    })
}

/// The table and aspect of field `index` of entity `row`.
fn field_aspect(
    pinned: &Pinned,
    row: &'static str,
    index: usize,
) -> Result<(TableId, SchemaAspectId), Error> {
    let entity = (pinned.core.program.entity(row)).ok_or(Error::unsupported(
        row,
        "a memo footprint names fields of declared entities",
    ))?;
    let layout = pinned.core.lowered.layout(entity.table())?;
    Ok((layout.table, layout.aspect_of(index)?))
}

/// Disclosed changes since `from`, or `None` if the prior commit cannot
/// be compared under the original posture within the diff limit.
fn changed_since(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: worth_id::CommitId,
) -> Result<Option<BTreeSet<Cell>>, Error> {
    let opened = pinned
        .core
        .try_open_view(pinned.branch(), pinned.reader, Some(from))?;
    // A revocation at reopen could hide a previously visible deletion.
    let Some(reopened) = opened.filter(|old| old.posture == disclosure.posture) else {
        return Ok(None);
    };
    let mut changed = BTreeSet::new();
    let within = disclosure
        .view
        .diff_from_within(&reopened.view, DIFF_LIMIT, &mut |diff| {
            changed.insert((diff.entity, diff.aspect));
            Ok(())
        })?;
    Ok(within.then_some(changed))
}
