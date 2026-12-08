use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    decode_checkpoint_certificate, release_checkpoint_batch_records_digest_v1,
    CheckpointCertificateKind, DurablePhysicalRootManifest, ReleaseCheckpointAccumulatorV2,
    ReleaseCheckpointCertificateV1, TierEpochCheckpointCertificateV1,
};

use crate::physical_runtime::{
    durability::ReopenedPhysicalBindingCompaction, RecordBootstrapDenial, RecordServingState,
};

pub(in crate::physical_runtime) struct ReleaseCheckpoint {
    pub(in crate::physical_runtime) root: DurablePhysicalRootManifest,
    pub(in crate::physical_runtime) accumulator: ReleaseCheckpointAccumulatorV2,
    pub(in crate::physical_runtime) tier: Option<TierEpochCheckpointCertificateV1>,
}

impl ReleaseCheckpoint {
    pub(in crate::physical_runtime) fn select(
        checkpoint: &ReopenedPhysicalBindingCompaction,
        state: &RecordServingState,
    ) -> Result<Option<Box<Self>>, RecordBootstrapDenial> {
        let ReopenedPhysicalBindingCompaction::NamespaceDurable(checkpoint) = checkpoint else {
            return Ok(None);
        };
        let deny = || RecordBootstrapDenial::RecoveredCheckpointCustodyMismatch;
        let Some((last, prefix)) = checkpoint.certificate_records().split_last() else {
            return Ok(None);
        };
        let (kind, payload) = decode_checkpoint_certificate(last).map_err(|_| deny())?;
        if kind != CheckpointCertificateKind::ReleasedDrop {
            return Err(deny());
        }

        let (tier, batch_frames) = match prefix.split_first() {
            Some((first, rest)) => {
                let (kind, payload) = decode_checkpoint_certificate(first).map_err(|_| deny())?;
                if kind == CheckpointCertificateKind::TierEpoch {
                    let tier =
                        TierEpochCheckpointCertificateV1::decode(payload).map_err(|_| deny())?;
                    (Some(tier), rest)
                } else {
                    (None, prefix)
                }
            }
            None => (None, prefix),
        };
        // Checkpoint capture writes any pending batches before the accumulator
        // that binds their ordered roster and the selected release head.
        let accumulator =
            match ReleaseCheckpointCertificateV1::decode(payload).map_err(|_| deny())? {
                ReleaseCheckpointCertificateV1::AccumulatorV2(accumulator) => accumulator,
                ReleaseCheckpointCertificateV1::NoRelease(_) if batch_frames.is_empty() => {
                    return Ok(None);
                }
                _ => return Err(deny()),
            };
        validate_batches(batch_frames, accumulator)?;
        let source = checkpoint.source();
        let bound = accumulator.base();
        let root = std::iter::once(&state.current_root)
            .chain(&state.prior_roots)
            .find(|root| root.generation() == source.root().generation())
            .ok_or_else(deny)?;
        if bound.checkpoint() != source.identity()
            || bound.root_generation() != root.generation()
            || source.root().tree_identity() != root.tree_identity()
            || <[u8; 32]>::from(Sha256::digest(root.encode(state.format.declaration())))
                != bound.root_sha256()
            || bound.tip().fate().lsn_end_exclusive() > checkpoint.wal_cutoff_lsn_exclusive()
        {
            return Err(deny());
        }
        match (state.current_root.tier_epoch_anchor(), tier) {
            (None, None) if state.free_space.tier_epoch_start().is_none() => {}
            (Some(anchor), Some(tier))
                if tier.checkpoint() == source.identity()
                    && tier.root_generation() == root.generation()
                    && tier.root_sha256() == bound.root_sha256()
                    && root.tier_epoch_anchor() == Some(anchor)
                    && tier.anchor() == anchor
                    && tier.intent().epoch_anchor() == anchor
                    && tier.completed_frame().lsn_end_exclusive()
                        <= checkpoint.wal_cutoff_lsn_exclusive()
                    && state.free_space.tier_epoch_start()
                        == Some(tier.intent().tier_epoch_start()) => {}
            _ => return Err(deny()),
        }
        Ok(Some(Box::new(Self {
            root: root.clone(),
            accumulator,
            tier,
        })))
    }
}

fn validate_batches(
    frames: &[Box<[u8]>],
    accumulator: ReleaseCheckpointAccumulatorV2,
) -> Result<(), RecordBootstrapDenial> {
    let deny = || RecordBootstrapDenial::RecoveredCheckpointCustodyMismatch;
    let bound = accumulator.base();
    if frames.len() != usize::from(bound.batch_count()) {
        return Err(deny());
    }
    if frames.is_empty() {
        return Ok(());
    }
    let mut batches = Vec::new();
    batches.try_reserve_exact(frames.len()).map_err(|_| {
        RecordBootstrapDenial::ResidencyUnavailable(
            crate::physical_runtime::cache::staging::PhysicalResidencyDenial::AllocationFailed
                .into(),
        )
    })?;
    for frame in frames {
        let (kind, payload) = decode_checkpoint_certificate(frame).map_err(|_| deny())?;
        let (CheckpointCertificateKind::ReleasedDrop, ReleaseCheckpointCertificateV1::Batch(batch)) = (
            kind,
            ReleaseCheckpointCertificateV1::decode(payload).map_err(|_| deny())?,
        ) else {
            return Err(deny());
        };
        if batch.checkpoint() != bound.checkpoint()
            || batch.root_generation() != bound.root_generation()
            || batch.root_sha256() != bound.root_sha256()
        {
            return Err(deny());
        }
        batches.push(batch);
    }
    let digest = release_checkpoint_batch_records_digest_v1(&batches).map_err(|_| deny())?;
    if digest != bound.batch_records_digest() {
        return Err(deny());
    }
    Ok(())
}
