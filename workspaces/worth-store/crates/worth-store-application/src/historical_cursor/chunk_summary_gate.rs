//! Producer-derived chunk kind summary verification before commitment hashing
//! (wired unconditionally into the normal production retention path; mutant
//! omission toggle strictly gated under `certification-test-authority`).
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use worth_relational::facade::identity::KindId;
use worth_runtime_world::facade::{HistoricalBasisRow, HistoricalReadDenial};

use super::chunk_format::{
    corrupt, seal_basis_chunks, BorrowedChunkRow, HistoricalChunkGeometry, SealedBasisChunks,
};

/// Certification-only mutant selector driving real production `M7` mutant-kill courts.
#[cfg(any(test, feature = "certification-test-authority"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoricalCursorCertificationMutant {
    None,
    RebindToHeadOnPruned,
    SkipTokenMacVerification,
    ResumeByPhysicalOffset,
    SkipPinLoanAcquisition,
    LocatorCoupledCommitment,
    SkipQueryDigestValidation,
    SkipBasisCommitmentValidation,
}

#[cfg(any(test, feature = "certification-test-authority"))]
thread_local! {
    static M3_OMIT_KIND_BEFORE_HASH: std::cell::Cell<Option<KindId>> = const { std::cell::Cell::new(None) };
}

/// Certification-only M3 mutant toggle: causes the chunk producer to omit `kind`
/// from its claimed summary BEFORE commitment hashing in `seal_basis_chunks`.
#[cfg(any(test, feature = "certification-test-authority"))]
pub fn certification_set_m3_omit_historical_summary_kind(kind: Option<KindId>) {
    M3_OMIT_KIND_BEFORE_HASH.with(|cell| cell.set(kind));
}

/// Producer-derived sorted kind summary for one historical chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalChunkKindSummary {
    record_kinds: Vec<KindId>,
}

impl HistoricalChunkKindSummary {
    pub fn derive_from_rows(rows: &[HistoricalBasisRow]) -> Self {
        let kinds: BTreeSet<KindId> = rows.iter().map(|r| r.kind_id).collect();
        Self {
            record_kinds: kinds.into_iter().collect(),
        }
    }

    pub fn from_claimed_kinds(kinds: impl IntoIterator<Item = KindId>) -> Self {
        let set: BTreeSet<KindId> = kinds.into_iter().collect();
        Self {
            record_kinds: set.into_iter().collect(),
        }
    }

    pub fn record_kinds(&self) -> &[KindId] {
        &self.record_kinds
    }

    pub fn may_contain_kind(&self, kind: KindId) -> bool {
        self.record_kinds.binary_search(&kind).is_ok()
    }

    pub fn from_strictly_ascending(
        record_kinds: Vec<KindId>,
    ) -> Result<Self, HistoricalReadDenial> {
        if !record_kinds.windows(2).all(|w| w[0] < w[1]) {
            return Err(corrupt());
        }
        Ok(Self { record_kinds })
    }

    pub(super) fn fold_into(&self, hasher: &mut Sha256) {
        hasher.update((self.record_kinds.len() as u32).to_le_bytes());
        for kind in &self.record_kinds {
            hasher.update(kind.0.to_le_bytes());
        }
    }
}

pub(super) fn fold_kind_summary_from_iter(
    hasher: &mut Sha256,
    kinds: impl IntoIterator<Item = KindId>,
) {
    HistoricalChunkKindSummary::from_claimed_kinds(kinds).fold_into(hasher);
}

pub(super) fn verify_borrowed_chunk_summary(
    rows: &[BorrowedChunkRow<'_>],
    claimed: &HistoricalChunkKindSummary,
) -> Result<(), HistoricalReadDenial> {
    let derived =
        HistoricalChunkKindSummary::from_claimed_kinds(rows.iter().map(|r| KindId(r.kind_id)));
    if derived != *claimed {
        return Err(corrupt());
    }
    Ok(())
}

/// Normal production pre-hash summary completeness gate called inside
/// `seal_basis_chunks` before folding a chunk's semantic commitment.
pub(super) fn verify_producer_chunk_summary_before_hash(
    rows: &[HistoricalBasisRow],
) -> Result<HistoricalChunkKindSummary, HistoricalReadDenial> {
    let derived = HistoricalChunkKindSummary::derive_from_rows(rows);
    #[cfg(any(test, feature = "certification-test-authority"))]
    let claimed = if let Some(omitted) = M3_OMIT_KIND_BEFORE_HASH.with(std::cell::Cell::get) {
        let filtered: Vec<KindId> = derived
            .record_kinds
            .iter()
            .copied()
            .filter(|k| *k != omitted)
            .collect();
        HistoricalChunkKindSummary {
            record_kinds: filtered,
        }
    } else {
        derived.clone()
    };
    #[cfg(not(any(test, feature = "certification-test-authority")))]
    let claimed = derived.clone();
    if claimed != derived {
        return Err(corrupt());
    }
    Ok(derived)
}

/// Seals canonical rows while verifying a producer-claimed summary BEFORE
/// commitment hashing (`M3`): omitting any present kind is refused before
/// sealing, never silently hashed into an incomplete summary.
pub fn seal_basis_chunks_verifying_summary(
    rows: Vec<HistoricalBasisRow>,
    geometry: HistoricalChunkGeometry,
    claimed_summary: &HistoricalChunkKindSummary,
) -> Result<(SealedBasisChunks, HistoricalChunkKindSummary), HistoricalReadDenial> {
    let derived = HistoricalChunkKindSummary::derive_from_rows(&rows);
    if *claimed_summary != derived {
        return Err(corrupt());
    }
    let sealed = seal_basis_chunks(rows, geometry)?;
    Ok((sealed, derived))
}
