//! Declared producers memoized over one pinned snapshot (tier two). The
//! equivalence contract: an output is reused only under the same recipe
//! (producer, version and output schema), the same inputs and seed, the
//! same disclosure posture, and the same versions of exactly the
//! footprint it may read. Its comparator is digest equality; its
//! invalidation basis is the disclosed rows that changed since the
//! audience's previous commit, so an edit moves only the readings whose
//! footprint it touched. An observational producer, or one declaring
//! `require_fresh_occurrence`, runs afresh and records its output.

mod footprint;

use std::collections::BTreeSet;

use worth_id::{Derivation, Domain, EntityId};
use worth_query_decl::{
    decode_atomic, encode_atomic, Declares, Evaluation, ProducerDecl, Reproducibility,
    WorthProducer,
};
use worth_relational::ReadView;
use worth_value::Value;

pub use footprint::{Confined, Reading};

use super::PinnedSnapshot;
use crate::disclose::Pinned;
use crate::home::DisclosureFingerprint;
use crate::memo::{MemoTag, Versions};
use crate::Error;

/// How many written rows a footprint advance diffs before restarting.
const DIFF_LIMIT: usize = 4096;

impl<P> PinnedSnapshot<P> {
    /// Answers producer `W` for `reading` from the home's memo, or runs
    /// `produce` over this snapshot, confined to the reading's footprint,
    /// and records its output.
    pub fn memoized<W: WorthProducer>(
        &self,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, Error>,
    ) -> Result<(W::Output, MemoTag), Error>
    where
        P: Declares<W>,
    {
        let decl = W::PRODUCER;
        let (key, found) = lookup(self.pinned(), decl, &reading)?;
        if let Some(output) = found {
            return Ok((decode_atomic(&output)?, MemoTag::Reused));
        }
        let confined = Confined {
            snapshot: self,
            reading: decl.name(),
            reads: decl.read_set(),
            rows: reading.rows,
        };
        let output = produce(&confined)?;
        remember(self.pinned(), key, encode_atomic(&output)?)?;
        Ok((output, MemoTag::Produced))
    }
}

/// The memo key of `reading` of `decl` over `pinned`, with the posture it
/// binds, and the output recorded under it, unless `decl` must run afresh.
fn lookup(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
) -> Result<(([u8; 32], DisclosureFingerprint), Option<Value>), Error> {
    if decl.evaluation() != Evaluation::Fresh {
        return Err(Error::unsupported(
            decl.name(),
            "only a fresh producer reaches the tier-two memo",
        ));
    }
    let key = memo_key(pinned, decl, reading)?;
    let found = match decl.requires_fresh_occurrence() {
        true => None,
        false => pinned.core.memo.lock()?.hit(&key.0),
    };
    Ok((key, found))
}

/// Records `output` under `key` only while the posture it binds still
/// stands: the memo lock is held across the re-check, so an output
/// produced under a posture that moved meanwhile is never recorded.
fn remember(
    pinned: &Pinned,
    (key, posture): ([u8; 32], DisclosureFingerprint),
    output: Value,
) -> Result<(), Error> {
    let mut memo = pinned.core.memo.lock()?;
    if cache_posture(pinned)? == posture {
        memo.record(key, output);
    }
    Ok(())
}

/// The posture a memo entry over `pinned` is keyed by: the one its view
/// is disclosed under, bound to the branch's current head when the policy
/// reads relation edges, since the head's edges fence the pinned commit.
fn cache_posture(pinned: &Pinned) -> Result<DisclosureFingerprint, Error> {
    pinned.posture()
}

/// The memo key of `reading` of `decl` over `pinned`, with the posture it
/// binds: the recipe, the inputs and seed, the posture, and the
/// footprint's versions.
fn memo_key(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
) -> Result<([u8; 32], DisclosureFingerprint), Error> {
    let posture = cache_posture(pinned)?;
    let view = pinned.view()?;
    let audience = (pinned.posture()?.bytes(), pinned.branch());
    let versions = pinned
        .core
        .footprints
        .lock()?
        .at(audience, pinned.commit(), &mut |from| {
            changed_since(&view, from)
        })?;
    let output = decl.output();
    let seed = match decl.reproducibility_posture() {
        Reproducibility::Exact | Reproducibility::Observational => 0,
        Reproducibility::Seeded => reading.seed,
    };
    let key = Derivation::new(Domain::Memo)
        .framed(decl.name().as_bytes())
        .u64(u64::from(decl.version()))
        .framed(output.namespace().as_bytes())
        .u64(u64::from(output.version()))
        .u64(output.schema_digest())
        .framed(reading.inputs)
        .u64(seed)
        .fixed(&posture.bytes());
    Ok((
        footprint(pinned, decl, reading, &versions, key).finish(),
        posture,
    ))
}

/// `key` extended with the versions of the reading's footprint: each row
/// it names, or each entity table its producer reads.
fn footprint(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
    versions: &Versions,
    key: Derivation,
) -> Derivation {
    match reading.rows {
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
    }
}

/// The rows `view` discloses differently from commit `from`; `None` when
/// `from` left the branch or more than the bound was written since.
fn changed_since(
    view: &ReadView,
    from: worth_id::CommitId,
) -> Result<Option<BTreeSet<EntityId>>, Error> {
    let mut changed = BTreeSet::new();
    let within = view.diff_from_within(from, DIFF_LIMIT, &mut |diff| {
        changed.insert(diff.entity);
        Ok(())
    });
    match within {
        Ok(true) => Ok(Some(changed)),
        Ok(false) | Err(worth_relational::Error::UnknownCommit(_)) => Ok(None),
        Err(other) => Err(other.into()),
    }
}
