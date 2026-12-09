//! The tier-two memo for recipes run over a read view. An entry is bound
//! to everything that decides what its producer could see (S8): the home,
//! the branch, the commit the view selects and the head whose rights fence
//! it, the audience's principal, the content of every authorization row
//! the view itself reads, and which expiring grants have lapsed at the
//! view's instant. An audience that may see less, or a revocation, never
//! reuses an output produced from more.
//!
//! The authorization rows are home rows, which are never rewound, so their
//! range count and newest stamp name their content within this home's
//! history: an insertion or rewrite raises the newest stamp for good, and
//! a deletion that is not covered by one lowers the count.

use sha2::{Digest, Sha256};
use worth_value::Value;

use super::{key_entities, Home};
use crate::commit::RootDelta;
use crate::rows::{cell, LoggedWrite, RowKey, RowSpace, Scope, SystemCluster};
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

/// Every home row an authorization decision reads: principals,
/// memberships, grants, then branch protections.
fn authority_ranges() -> [std::ops::RangeInclusive<RowKey>; 2] {
    let first = RowKey::cluster_range(Scope::Home, SystemCluster::Principals.id());
    let last = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
    [
        *first.start()..=*last.end(),
        RowKey::cluster_range(Scope::Home, SystemCluster::BranchProtections.id()),
    ]
}

/// The digest of what the view's audience may see, beyond its commit.
fn disclosure_binding(rows: &RowSpace, view: &ReadView) -> Result<[u8; 32], Error> {
    let mut hash = Sha256::new();
    for range in authority_ranges() {
        let stamp = rows.range_stamp(&range)?;
        hash.update(stamp.count.to_le_bytes());
        let newest = stamp.newest.unwrap_or(worth_id::Stamp::ZERO);
        hash.update(newest.epoch().get().to_le_bytes());
        hash.update(newest.seq().get().to_le_bytes());
    }
    let at = view.audience().at();
    let grants = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
    let mut lapsed = 0u64;
    rows.scan(&grants, |_, row| {
        if matches!(row.cell().get(4), Some(Value::Timestamp(expiry)) if at >= *expiry) {
            lapsed += 1;
        }
    })?;
    hash.update(lapsed.to_le_bytes());
    Ok(hash.finalize().into())
}

fn entry_key(digest: [u8; 32]) -> RowKey {
    let (entity, item) = key_entities(digest);
    RowKey::system(
        Scope::Home,
        SystemCluster::Memo,
        entity,
        worth_id::SchemaAspectId::new(u32::MAX),
    )
    .with_item(item)
}

impl Home {
    /// Answers `request` from an entry bound to `view`'s disclosure, or
    /// runs `produce` over `view` and records its output.
    pub fn memoized(
        &self,
        view: &ReadView,
        request: MemoRequest,
        produce: impl FnOnce(&ReadView) -> Result<Vec<Value>, Error>,
    ) -> Result<(Vec<Value>, MemoTag), Error> {
        let mut produce = Some(produce);
        self.memo_entry(view, request, &mut |view| {
            produce
                .take()
                .map_or(Err(Error::Poisoned), |produce| produce(view))
        })
    }

    fn memo_entry(
        &self,
        view: &ReadView,
        request: MemoRequest,
        produce: &mut dyn FnMut(&ReadView) -> Result<Vec<Value>, Error>,
    ) -> Result<(Vec<Value>, MemoTag), Error> {
        let root = self.root()?;
        if view.root.home != root.home {
            return Err(Error::ForeignView);
        }
        let seed = match request.reproducibility {
            Reproducibility::Exact => [0, 0],
            Reproducibility::Seeded(seed) => [1, seed],
            Reproducibility::Observational => [2, 0],
        };
        let principal = view.audience().principal();
        let digest: [u8; 32] = Sha256::new()
            .chain_update(root.home.to_bytes())
            .chain_update(request.recipe.to_le_bytes())
            .chain_update(request.inputs)
            .chain_update(seed[0].to_le_bytes())
            .chain_update(seed[1].to_le_bytes())
            .chain_update(view.branch().get().to_le_bytes())
            .chain_update(view.commit().to_bytes())
            .chain_update(view.head.id.to_bytes())
            .chain_update(principal.table().get().to_le_bytes())
            .chain_update(principal.slot().to_le_bytes())
            .chain_update(principal.generation().to_le_bytes())
            .chain_update(disclosure_binding(&view.root.home_rows, view)?)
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
        let output = produce(view)?;
        let written = cell(output.clone());
        self.moved(|_| {
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite::authored(key, Some(written))],
                effects: Vec::new(),
            })
        })?;
        Ok((output, MemoTag::Produced))
    }
}
