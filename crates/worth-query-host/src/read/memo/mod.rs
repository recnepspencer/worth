//! Declared producers memoized over one pinned snapshot (tier two). The
//! equivalence contract: an output is reused only under the same recipe
//! (producer, version and output schema), the same inputs and seed, the
//! same disclosure posture, and the same versions of exactly the
//! footprint it may read. Its comparator is digest equality; its
//! invalidation basis is the disclosed fields and edges changed since the
//! audience's previous commit, so an edit moves only the readings whose
//! footprint it touched; a producer declaring `memo(Entity::FIELD, ..)`
//! is moved by edits of those fields alone. An observational producer, or one declaring
//! `require_fresh_occurrence`, runs afresh and records its output.

mod footprint;
mod persisted;
mod stats;

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_home::ReleaseFence;
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_query_decl::{
    decode_atomic, encode_atomic, Declares, Evaluation, Producer, ProducerDecl, Reproducibility,
    WorthProducer,
};
use worth_relational::ReadView;

pub use footprint::{Confined, Reading};
pub use persisted::MemoWriter;

use super::PinnedSnapshot;
use crate::disclose::Pinned;
use crate::home::DisclosureFingerprint;
use crate::memo::{Cell, FlightKey, Lookup, MemoStore, Versions};
use crate::Error;

/// How many written rows a footprint advance diffs before restarting.
const DIFF_LIMIT: usize = 4096;

fn fresh_producer<W: WorthProducer>() -> Result<ProducerDecl, Error> {
    let decl = W::PRODUCER;
    if decl.evaluation() != Evaluation::Fresh {
        return Err(Error::unsupported(
            decl.name(),
            "only a fresh producer reaches the tier-two memo",
        ));
    }
    Ok(decl)
}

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
        P: Declares<Producer, W>,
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
        P: Declares<Producer, W>,
    {
        let decl = fresh_producer::<W>()?;
        let pinned = self.pinned();
        let memo = &pinned.core.memo;
        let mut refreshed = false;
        let (disclosure, publication) = loop {
            let (key, disclosure) = memo_key(pinned, decl, &reading)?;
            let lookup = (!decl.requires_fresh_occurrence())
                .then(|| MemoStore::acquire(memo, FlightKey::Produce(key)))
                .transpose()?;
            // Reopening a footprint or waiting for another producer can
            // cross a revocation. Refresh before invoking the FnOnce.
            if disclosure.current(pinned)? {
                let (from, value) = match lookup {
                    Some(Lookup::Resident(value)) => value,
                    Some(Lookup::Retry) => continue,
                    Some(Lookup::Shared(value)) => {
                        memo.lock()?.shared_hit();
                        value
                    }
                    Some(Lookup::Lead(leader)) => break (disclosure, Some((key, Some(leader)))),
                    None => break (disclosure, Some((key, None))),
                };
                let hit = decode_atomic(&value);
                // A hit has no read evidence: it is released, and saved,
                // only while its exact view is. A stale hit leaves the
                // producer unused, so it can still answer a fresh key.
                if disclosure.current(pinned)? {
                    if let (Some(slot), Ok(_)) = (slot, &hit) {
                        slot.save(pinned, decl, &reading, &disclosure, &value)?;
                    }
                    let output = hit?;
                    stats::record(pinned, decl, &disclosure, &reading, Some(from))?;
                    return Ok(output);
                }
            }
            if refreshed {
                // The key moved twice. Compute directly without a cache write.
                break (MemoDisclosure::capture(pinned)?, None);
            }
            refreshed = true;
        };
        stats::record(pinned, decl, &disclosure, &reading, None)?;
        let snapshot = Self {
            pinned: Arc::new(
                self.pinned
                    .for_producer(disclosure.posture, &disclosure.view),
            ),
            program: self.program,
        };
        // Every producer reads through `Confined`; an outer pin read traps.
        #[cfg(debug_assertions)]
        let scope = pinned.core.lowered.settlement.enter();
        let produced = produce(&Confined {
            snapshot: &snapshot,
            reading: decl.name(),
            reads: decl.read_set(),
            rows: reading.rows,
            relation: reading.relation,
            fields: decl.memo_footprint().map(|footprint| footprint.fields()),
        })
        .and_then(|output| Ok((encode_atomic(&output)?, output)));
        #[cfg(debug_assertions)]
        drop(scope);
        let views = snapshot.pinned().producer_views()?;
        let evidence: Vec<_> = views.iter().map(Arc::as_ref).collect();
        let fence = ReleaseFence::Views(&evidence);
        let (encoded, output) = pinned.core.release_after(fence, None, || produced)?;
        // Only a released reading is shared or saved. A temporary grant can
        // vanish, restoring the original fingerprint: never publish one
        // that crossed postures under either key.
        if let Some((key, leader)) = publication
            && views.len() == 1
            && disclosure.current(pinned)?
        {
            let encoded = Arc::new(encoded);
            let cached = (pinned.commit(), Arc::clone(&encoded));
            match leader {
                Some(leader) => leader.publish(cached),
                None => memo.lock()?.record(key, cached),
            }
            if let Some(slot) = slot {
                slot.save(pinned, decl, &reading, &disclosure, &encoded)?;
            }
        }
        Ok(output)
    }
}

/// The exact view used for a cache key. Only a newly computed answer
/// carries enough evidence to survive a change in disclosure posture.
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
        match pinned.release_after(&self.view, || Ok(())) {
            Ok(()) => Ok(self.same_view(&Self::capture(pinned)?)),
            Err(Error::ReleaseUnavailable) => Ok(false),
            Err(failed) => Err(failed),
        }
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
        reading.relation,
    );
    let versions = pinned
        .core
        .footprints
        .lock()?
        .at(audience, pinned.commit(), &mut |from| {
            changed_since(pinned, &disclosure, from, reading.relation)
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
                        .fixed(&versions.cell(Cell::Field(row, aspect)).to_bytes())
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
            let key = if let Some(name) = reading.relation {
                let kind = pinned.core.lowered.relation(name)?;
                rows.iter()
                    .fold(key.u64(4).framed(name.as_bytes()), |key, &owner| {
                        key.fixed(&versions.cell(Cell::Incident(kind, owner)).to_bytes())
                    })
            } else {
                key.u64(1)
            };
            (rows.into_iter()).fold(key, |key, row| {
                key.fixed(&row.to_le_bytes())
                    .fixed(&versions.row(row).to_bytes())
            })
        }
        None => {
            let mut key = key.u64(0);
            for relation in pinned.core.program.parts().relations {
                if decl.read_set().contains(&relation.name()) {
                    let kind = relation.kind().get();
                    key = key
                        .u64(u64::from(kind))
                        .fixed(&versions.cell(Cell::Adjacency(kind)).to_bytes());
                }
            }
            let tables: BTreeSet<_> = (decl.read_set().iter())
                .filter_map(|name| pinned.core.program.entity(name))
                .map(|entity| entity.table())
                .collect();
            (tables.into_iter()).fold(key, |key, table| {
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
    relation: Option<&'static str>,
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
            changed.insert(Cell::Field(diff.entity, diff.aspect));
            Ok(())
        })?;
    if !within {
        return Ok(None);
    }
    // Ordinary readings share table versions. Owner readings advance
    // independently so an unused relation never needs endpoint postings.
    let owner = relation
        .map(|name| pinned.core.lowered.relation(name))
        .transpose()?;
    let kinds = match owner {
        Some(kind) => BTreeSet::from([kind]),
        None => {
            let parts = pinned.core.program.parts();
            parts
                .relations
                .iter()
                .filter(|r| {
                    parts
                        .producers
                        .iter()
                        .any(|p| p.read_set().contains(&r.name()))
                })
                .map(|r| r.kind().get())
                .collect()
        }
    };
    if !kinds.is_empty()
        && !disclosure.view.changed_adjacency_from(
            &reopened.view,
            kinds,
            owner.is_some(),
            &mut |kind, a, b| {
                if owner.is_some() {
                    changed.insert(Cell::Incident(kind, a));
                    changed.insert(Cell::Incident(kind, b));
                } else {
                    changed.insert(Cell::Adjacency(kind));
                }
                changed.len() <= DIFF_LIMIT
            },
        )?
    {
        return Ok(None);
    }
    if let Some(kind) = owner
        && !footprint::projected_changes(&disclosure.view, kind, &mut changed)?
    {
        return Ok(None);
    }
    Ok(Some(changed))
}
