use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    decode_checkpoint_certificate, CheckpointCertificateKind, DurablePhysicalRootManifest,
    ReleaseCheckpointAccumulatorV2, ReleaseCheckpointCertificateV1,
    TierEpochCheckpointCertificateV1,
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
        let mut certificates = checkpoint.certificate_records().iter();
        let Some(first) = certificates.next() else {
            return Ok(None);
        };
        let (kind, payload) = decode_checkpoint_certificate(first).map_err(|_| deny())?;
        let (tier, kind, payload) = if kind == CheckpointCertificateKind::TierEpoch {
            let tier = TierEpochCheckpointCertificateV1::decode(payload).map_err(|_| deny())?;
            let next = certificates.next().ok_or_else(deny)?;
            let (kind, payload) = decode_checkpoint_certificate(next).map_err(|_| deny())?;
            (Some(tier), kind, payload)
        } else {
            (None, kind, payload)
        };
        if kind != CheckpointCertificateKind::ReleasedDrop {
            return Ok(None);
        }
        let ReleaseCheckpointCertificateV1::AccumulatorV2(accumulator) =
            ReleaseCheckpointCertificateV1::decode(payload).map_err(|_| deny())?
        else {
            return Ok(None);
        };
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
        for frame in certificates {
            let (kind, payload) = decode_checkpoint_certificate(frame).map_err(|_| deny())?;
            if kind != CheckpointCertificateKind::ReleasedDrop
                || !matches!(
                    ReleaseCheckpointCertificateV1::decode(payload),
                    Ok(ReleaseCheckpointCertificateV1::Batch(_))
                )
            {
                return Err(deny());
            }
        }
        Ok(Some(Box::new(Self {
            root: root.clone(),
            accumulator,
            tier,
        })))
    }
}
