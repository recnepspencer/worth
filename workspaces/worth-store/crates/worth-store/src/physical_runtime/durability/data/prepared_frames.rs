use worth_proof::CanonicalVec;
use worth_store_physical_format::wal::{LogSequenceNumber, WalLsnRange};
use worth_store_physical_format::{
    PhysicalRecordFormatDeclaration, PhysicalRewriteRedo, UnsealedDataFrame,
};

use super::page_wal_basis::PageWalStampDenial;
use super::{
    AdmittedDataFrame, BoundDataFrame, CertifiedPriorPageBasis, PageWalBasis,
    PhysicalDataFrameIdentity, PhysicalRedoLsn, PhysicalRedoTargetClaim,
};

#[cfg(test)]
#[path = "prepared_frames/hot_path_proof_tests.rs"]
mod hot_path_proof_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalDataPlanBindingDenial {
    EmptyFrameSet,
    EmptyRedoDelta,
    RedoOrdinalOutOfRange,
    LsnOverflow,
    InvalidFrame,
    InvalidWalBasis,
}

pub(in crate::physical_runtime) struct PreparedPhysicalDataFrame {
    prior: CertifiedPriorPageBasis,
    redo_ordinals: CanonicalVec<u32>,
    frame: AdmittedDataFrame,
}

pub(in crate::physical_runtime) struct PreparedFrameDataPlan {
    frames: Vec<PreparedPhysicalDataFrame>,
    record_count: u32,
    rewrite: Option<PhysicalRewriteRedo>,
}

pub(in crate::physical_runtime) struct WalBoundPhysicalDataFrame {
    basis: PageWalBasis,
    frame: BoundDataFrame,
}

pub(in crate::physical_runtime) struct WalBoundFrameDataPlan {
    frames: Vec<WalBoundPhysicalDataFrame>,
    record_count: u32,
    redo_targets: Vec<CanonicalVec<PhysicalRedoTargetClaim>>,
    rewrite: Option<PhysicalRewriteRedo>,
}

impl PreparedPhysicalDataFrame {
    /// Admits one unsealed candidate data frame without reading its bytes:
    /// the encoder recorded the subject, format, length and page LSN it
    /// wrote, and admission ties them to `target` and `prior.page_lsn()`. The
    /// frame is sealed once, when the plan binds to its WAL range.
    pub(in crate::physical_runtime) fn new(
        target: PhysicalDataFrameIdentity,
        prior: CertifiedPriorPageBasis,
        redo_ordinals: Vec<u32>,
        frame: UnsealedDataFrame,
        format: PhysicalRecordFormatDeclaration,
    ) -> Result<Self, PhysicalDataPlanBindingDenial> {
        if !prior.admits_target(target) {
            return Err(PhysicalDataPlanBindingDenial::InvalidFrame);
        }
        let frame = AdmittedDataFrame::admit(target, format, frame)
            .filter(|frame| frame.page_lsn() == prior.page_lsn())
            .ok_or(PhysicalDataPlanBindingDenial::InvalidFrame)?;
        let redo_ordinals = CanonicalVec::try_from_sorted(redo_ordinals)
            .map_err(|_| PhysicalDataPlanBindingDenial::EmptyRedoDelta)?;
        if redo_ordinals.as_slice().is_empty() {
            return Err(PhysicalDataPlanBindingDenial::EmptyRedoDelta);
        }
        Ok(Self {
            prior,
            redo_ordinals,
            frame,
        })
    }
}

impl PreparedFrameDataPlan {
    pub(in crate::physical_runtime) fn frame_count_and_bytes(&self) -> (u64, u64) {
        let bytes = self.frames.iter().fold(0u64, |acc, frame| {
            acc.saturating_add(frame.frame.len() as u64)
        });
        (self.frames.len() as u64, bytes)
    }

    pub(in crate::physical_runtime) fn new(
        frames: Vec<PreparedPhysicalDataFrame>,
        record_count: u32,
    ) -> Result<Self, PhysicalDataPlanBindingDenial> {
        if frames.is_empty() {
            return Err(PhysicalDataPlanBindingDenial::EmptyFrameSet);
        }
        if record_count == 0
            || frames.iter().any(|frame| {
                frame
                    .redo_ordinals
                    .as_slice()
                    .iter()
                    .any(|ordinal| *ordinal >= record_count)
            })
        {
            return Err(PhysicalDataPlanBindingDenial::RedoOrdinalOutOfRange);
        }
        Ok(Self {
            frames,
            record_count,
            rewrite: None,
        })
    }

    pub(in crate::physical_runtime) fn with_rewrite(
        mut self,
        rewrite: PhysicalRewriteRedo,
    ) -> Self {
        self.rewrite = Some(rewrite);
        self
    }

    /// New artifact bytes this plan will retain, one charge per artifact generation.
    pub(in crate::physical_runtime) fn retained_growth(
        &self,
    ) -> Vec<(worth_store_physical_format::RecordArtifactFile, u64)> {
        let mut charges = std::collections::BTreeMap::<
            worth_store_physical_format::RecordArtifactFile,
            u64,
        >::new();
        for frame in &self.frames {
            let target = frame.frame.target();
            let artifact = target.coordinate().artifact();
            if !matches!(
                artifact,
                worth_store_physical_format::RecordArtifactFile::Segment { .. }
                    | worth_store_physical_format::RecordArtifactFile::ExtentArena { .. }
            ) {
                continue;
            }
            let entry = charges.entry(artifact).or_insert(0);
            *entry = entry.saturating_add(u64::from(target.coordinate().length()));
        }
        charges.into_iter().collect()
    }

    pub(in crate::physical_runtime) fn bind(
        self,
        range: WalLsnRange,
    ) -> Result<WalBoundFrameDataPlan, (Self, PhysicalDataPlanBindingDenial)> {
        let rewrite = self.rewrite;
        match bind_frames(self.frames, self.record_count, range) {
            Ok(mut plan) => {
                plan.rewrite = rewrite;
                Ok(plan)
            }
            Err((frames, denial)) => Err((
                Self {
                    frames,
                    record_count: self.record_count,
                    rewrite,
                },
                denial,
            )),
        }
    }
}

impl WalBoundFrameDataPlan {
    pub(in crate::physical_runtime) fn redo_targets(
        &self,
    ) -> &[CanonicalVec<PhysicalRedoTargetClaim>] {
        &self.redo_targets
    }

    pub(in crate::physical_runtime) fn frames(&self) -> &[WalBoundPhysicalDataFrame] {
        &self.frames
    }

    pub(in crate::physical_runtime) const fn rewrite(&self) -> Option<PhysicalRewriteRedo> {
        self.rewrite
    }

    pub(in crate::physical_runtime) fn into_prepared(self) -> PreparedFrameDataPlan {
        let frames = self.frames.into_iter().map(unbind_frame).collect();
        PreparedFrameDataPlan {
            frames,
            record_count: self.record_count,
            rewrite: self.rewrite,
        }
    }
}

impl WalBoundPhysicalDataFrame {
    pub(in crate::physical_runtime) const fn basis(&self) -> &PageWalBasis {
        &self.basis
    }

    pub(in crate::physical_runtime) fn bytes(&self) -> &[u8] {
        self.frame.bytes()
    }

    pub(in crate::physical_runtime) fn shared_bytes(&self) -> std::sync::Arc<Vec<u8>> {
        self.frame.shared_bytes()
    }
}

fn bind_frames(
    frames: Vec<PreparedPhysicalDataFrame>,
    record_count: u32,
    range: WalLsnRange,
) -> Result<
    WalBoundFrameDataPlan,
    (
        Vec<PreparedPhysicalDataFrame>,
        PhysicalDataPlanBindingDenial,
    ),
> {
    let mut bound = Vec::with_capacity(frames.len());
    let mut targets = vec![Vec::new(); record_count as usize];
    let mut remaining = frames.into_iter();
    while let Some(frame) = remaining.next() {
        let delta = match bind_delta(&frame, range) {
            Ok(delta) => delta,
            Err(denial) => return Err((restore(bound, frame, remaining), denial)),
        };
        let PreparedPhysicalDataFrame {
            prior,
            redo_ordinals,
            frame: admitted,
        } = frame;
        // A refused stamp returns the admitted frame unchanged.
        let (basis, sealed) = match PageWalBasis::stamp_frame(prior, delta, admitted) {
            Ok(stamped) => stamped,
            Err((PageWalStampDenial::NotCausalExtension, admitted)) => {
                let current = PreparedPhysicalDataFrame {
                    prior,
                    redo_ordinals,
                    frame: admitted,
                };
                return Err((
                    restore(bound, current, remaining),
                    PhysicalDataPlanBindingDenial::InvalidWalBasis,
                ));
            }
        };
        let claim = PhysicalRedoTargetClaim::new(basis.target(), basis.resulting_payload_digest());
        for ordinal in redo_ordinals.as_slice() {
            targets[*ordinal as usize].push(claim);
        }
        bound.push(WalBoundPhysicalDataFrame {
            basis,
            frame: sealed,
        });
    }
    let mut redo_targets = Vec::with_capacity(targets.len());
    for claims in targets {
        let claims = match CanonicalVec::try_from_sorted(claims) {
            Ok(claims) => claims,
            Err(_) => {
                let frames = bound.into_iter().map(unbind_frame).collect::<Vec<_>>();
                return Err((frames, PhysicalDataPlanBindingDenial::EmptyRedoDelta));
            }
        };
        redo_targets.push(claims);
    }
    Ok(WalBoundFrameDataPlan {
        frames: bound,
        record_count,
        redo_targets,
        rewrite: None,
    })
}

fn bind_delta(
    frame: &PreparedPhysicalDataFrame,
    range: WalLsnRange,
) -> Result<CanonicalVec<PhysicalRedoLsn>, PhysicalDataPlanBindingDenial> {
    let delta = frame
        .redo_ordinals
        .as_slice()
        .iter()
        .map(|ordinal| {
            let value = range
                .start()
                .get()
                .checked_add(u64::from(*ordinal))
                .ok_or(PhysicalDataPlanBindingDenial::LsnOverflow)?;
            let lsn = LogSequenceNumber::new(value);
            if !range.contains(lsn) {
                return Err(PhysicalDataPlanBindingDenial::RedoOrdinalOutOfRange);
            }
            Ok(PhysicalRedoLsn::new(*ordinal, lsn))
        })
        .collect::<Result<Vec<_>, _>>()?;
    CanonicalVec::try_from_sorted(delta).map_err(|_| PhysicalDataPlanBindingDenial::EmptyRedoDelta)
}

fn restore(
    bound: Vec<WalBoundPhysicalDataFrame>,
    current: PreparedPhysicalDataFrame,
    remaining: impl Iterator<Item = PreparedPhysicalDataFrame>,
) -> Vec<PreparedPhysicalDataFrame> {
    bound
        .into_iter()
        .map(unbind_frame)
        .chain(std::iter::once(current))
        .chain(remaining)
        .collect()
}

/// Abandons the seal at the prior page LSN the frame was admitted at,
/// restoring the admitted frame exactly.
fn unbind_frame(frame: WalBoundPhysicalDataFrame) -> PreparedPhysicalDataFrame {
    PreparedPhysicalDataFrame {
        prior: frame.basis.prior(),
        redo_ordinals: CanonicalVec::try_from_sorted(
            frame
                .basis
                .delta()
                .iter()
                .map(|redo| redo.ordinal())
                .collect(),
        )
        .expect("the bound delta preserves canonical nonempty ordinals"),
        frame: frame.frame.unseal(frame.basis.prior().page_lsn()),
    }
}
