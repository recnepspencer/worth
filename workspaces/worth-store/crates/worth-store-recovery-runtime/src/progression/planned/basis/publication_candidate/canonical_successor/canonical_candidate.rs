//! Where the canonical successor's artifacts go. One derivation serves both
//! recovery publication paths: each artifact is compared with a dead writer's
//! observed candidate, or kept as recovery's own successor. Recovery's own
//! roots are therefore the roots the writer's copy-on-write planner makes, so
//! a writer candidate collapsed onto roots recovery republishes still matches.
use worth_store_physical_format::{PhysicalRecordFormatDeclaration, RecordArtifactFile};

use super::super::CandidateBuildDenial;
use crate::entry::{
    PhysicalRecoverySuccessorCandidateDenial, PhysicalRecoverySuccessorCandidateMismatch,
};
use crate::progression::planned::basis::RecoveryObservedCandidateArtifact;
use crate::progression::planned::PlanningResidentAllowance;

pub(in super::super) struct CanonicalCandidate<'observed> {
    pub(super) format: PhysicalRecordFormatDeclaration,
    generation: u64,
    target: Target<'observed>,
    largest_scratch_bytes: u64,
}

enum Target<'observed> {
    /// A dead writer's candidate: every canonical artifact must be one of
    /// these, byte for byte, and every one of these must be produced.
    Observed {
        artifacts: &'observed [RecoveryObservedCandidateArtifact],
        matched: usize,
    },
    /// Recovery's own successor, in production order.
    Emitted(Vec<(RecordArtifactFile, Box<[u8]>)>),
}

impl<'observed> CanonicalCandidate<'observed> {
    pub(in super::super) fn observed(
        format: PhysicalRecordFormatDeclaration,
        generation: u64,
        artifacts: &'observed [RecoveryObservedCandidateArtifact],
    ) -> Result<Self, CandidateBuildDenial> {
        if artifacts
            .windows(2)
            .any(|pair| pair[0].artifact >= pair[1].artifact)
        {
            return Err(CandidateBuildDenial::Invalid);
        }
        Ok(Self {
            format,
            generation,
            target: Target::Observed {
                artifacts,
                matched: 0,
            },
            largest_scratch_bytes: 0,
        })
    }

    pub(in super::super) const fn emitted(
        format: PhysicalRecordFormatDeclaration,
        generation: u64,
    ) -> Self {
        Self {
            format,
            generation,
            target: Target::Emitted(Vec::new()),
            largest_scratch_bytes: 0,
        }
    }

    /// One canonical artifact. Its encoder already charged `expected`.
    pub(super) fn produce(
        &mut self,
        artifact: RecordArtifactFile,
        expected: Vec<u8>,
        allowance: &mut PlanningResidentAllowance,
    ) -> Result<(), CandidateBuildDenial> {
        if expected.is_empty() {
            return Err(CandidateBuildDenial::Invalid);
        }
        if let Target::Emitted(artifacts) = &mut self.target {
            let bytes = allowance.charge_boxed_slice(expected)?;
            allowance.grow(artifacts, 1)?;
            artifacts.push((artifact, bytes));
            return Ok(());
        }
        let backing_bytes = PlanningResidentAllowance::vector_bytes(&expected)?;
        let compared = self.compare_artifact(artifact, &expected);
        drop(expected);
        allowance.release(backing_bytes);
        compared
    }

    fn compare_artifact(
        &mut self,
        artifact: RecordArtifactFile,
        expected: &[u8],
    ) -> Result<(), CandidateBuildDenial> {
        self.largest_scratch_bytes = self.largest_scratch_bytes.max(
            expected
                .len()
                .try_into()
                .map_err(|_| CandidateBuildDenial::Invalid)?,
        );
        let Target::Observed { artifacts, matched } = &mut self.target else {
            return Err(CandidateBuildDenial::Invalid);
        };
        let mismatch = match artifacts.binary_search_by_key(&artifact, |observed| observed.artifact)
        {
            Err(_) => PhysicalRecoverySuccessorCandidateMismatch::SuccessorArtifactInventory,
            Ok(index) if artifacts[index].bytes.as_ref() != expected => {
                PhysicalRecoverySuccessorCandidateMismatch::SuccessorArtifactBytes
            }
            Ok(_) => {
                *matched = matched
                    .checked_add(1)
                    .ok_or(CandidateBuildDenial::Invalid)?;
                return Ok(());
            }
        };
        Err(conflict(self.generation, artifact, mismatch))
    }

    /// Every observed artifact was produced: the largest comparison scratch.
    pub(in super::super) fn finish_match(self) -> Result<u64, CandidateBuildDenial> {
        match self.target {
            Target::Observed { artifacts, matched } if matched == artifacts.len() => {
                Ok(self.largest_scratch_bytes)
            }
            Target::Observed { .. } => Err(conflict(
                self.generation,
                RecordArtifactFile::RootManifest {
                    generation: self.generation,
                },
                PhysicalRecoverySuccessorCandidateMismatch::SuccessorArtifactInventory,
            )),
            Target::Emitted(_) => Err(CandidateBuildDenial::Invalid),
        }
    }

    /// Recovery's own successor artifacts, still charged to the allowance.
    pub(in super::super) fn into_emitted(
        self,
    ) -> Result<Vec<(RecordArtifactFile, Box<[u8]>)>, CandidateBuildDenial> {
        match self.target {
            Target::Emitted(artifacts) => Ok(artifacts),
            Target::Observed { .. } => Err(CandidateBuildDenial::Invalid),
        }
    }
}

const fn conflict(
    generation: u64,
    artifact: RecordArtifactFile,
    mismatch: PhysicalRecoverySuccessorCandidateMismatch,
) -> CandidateBuildDenial {
    CandidateBuildDenial::SuccessorCandidate(PhysicalRecoverySuccessorCandidateDenial::Conflict {
        artifact,
        generation,
        mismatch,
    })
}
