//! The tier-two memo for recipes run over a read view. An entry is bound
//! to the view's [`DisclosureFingerprint`](crate::DisclosureFingerprint) —
//! everything that decides what its producer could see (S8) — so an
//! audience that may see less, or a revocation, never reuses an output
//! produced from more.

use sha2::{Digest, Sha256};
use worth_value::Value;

use super::{key_entities, Home};
use crate::commit::RootDelta;
use crate::lifecycle::{admit, MemoizeOp};
use crate::rows::{cell, LoggedWrite, RowKey, SystemCluster};
use crate::view::ReadView;
use crate::Error;

/// How far a recipe's output is a function of what it read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reproducibility {
    /// The same reads always produce the same output.
    Exact,
    /// The same reads and seed always produce the same output.
    Seeded(u64),
    /// The output observes something outside the home; reusing it is
    /// reusing an earlier observation.
    Observational,
}

/// Whether a memoized call ran its producer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoTag {
    Produced,
    Reused,
}

/// One memoized call: the recipe, the caller's digest of its inputs, and
/// how reproducible its output is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoRequest {
    recipe: u64,
    inputs: [u8; 32],
    reproducibility: Reproducibility,
    fresh: bool,
}

impl MemoRequest {
    /// An observational recipe requires a fresh occurrence by default.
    pub fn new(recipe: u64, inputs: [u8; 32], reproducibility: Reproducibility) -> Self {
        Self {
            recipe,
            inputs,
            reproducibility,
            fresh: reproducibility == Reproducibility::Observational,
        }
    }

    /// Runs the producer even when an entry would answer, and records its
    /// output for later calls.
    pub fn require_fresh_occurrence(mut self, fresh: bool) -> Self {
        self.fresh = fresh;
        self
    }
}

fn entry_key(digest: [u8; 32]) -> RowKey {
    let (entity, item) = key_entities(digest);
    RowKey::system(
        SystemCluster::Memo,
        entity,
        worth_id::SchemaAspectId::new(u32::MAX),
    )
    .with_item(item)
}

impl Home {
    /// Answers `request` from an entry bound to `view`'s disclosure, or
    /// runs `produce` over `view` and records its output.
    /// A refusal of `produce` is returned as it was raised, in the
    /// caller's error type.
    pub fn memoized<E: From<Error>>(
        &self,
        view: &ReadView,
        request: MemoRequest,
        produce: impl FnOnce(&ReadView) -> Result<Vec<Value>, E>,
    ) -> Result<(Vec<Value>, MemoTag), E> {
        let mut produce = Some(produce);
        self.memo_entry(view, request, &mut |view| {
            produce
                .take()
                .map_or(Err(Error::Poisoned.into()), |produce| produce(view))
        })
    }

    fn memo_entry<E: From<Error>>(
        &self,
        view: &ReadView,
        request: MemoRequest,
        produce: &mut dyn FnMut(&ReadView) -> Result<Vec<Value>, E>,
    ) -> Result<(Vec<Value>, MemoTag), E> {
        let root = self.root()?;
        if view.root.home != root.home {
            return Err(Error::ForeignView.into());
        }
        let seed = match request.reproducibility {
            Reproducibility::Exact => [0, 0],
            Reproducibility::Seeded(seed) => [1, seed],
            Reproducibility::Observational => [2, 0],
        };
        let digest: [u8; 32] = Sha256::new()
            .chain_update(root.home.to_bytes())
            .chain_update(request.recipe.to_le_bytes())
            .chain_update(request.inputs)
            .chain_update(seed[0].to_le_bytes())
            .chain_update(seed[1].to_le_bytes())
            .chain_update(view.disclosure_fingerprint()?.bytes())
            .finalize()
            .into();
        let key = entry_key(digest);
        if let Some(row) = (!request.fresh)
            .then(|| root.home_rows.get(&key))
            .transpose()?
            .flatten()
        {
            return Ok((row.cell().to_vec(), MemoTag::Reused));
        }
        // An answer from an entry already recorded publishes nothing, so a
        // closing home still gives it; the `Memoize` row covers recording
        // a new entry, and is admitted before the producer runs, so a
        // closing home refuses a miss without doing its work.
        let pass = admit::<MemoizeOp>(&self.shared.admission)?;
        let output = produce(view)?;
        let written = cell(output.clone());
        self.moved(&pass, &[], |_| {
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite::authored(key, Some(written.clone()))],
                effects: Vec::new(),
            })
        })?;
        Ok((output, MemoTag::Produced))
    }
}
