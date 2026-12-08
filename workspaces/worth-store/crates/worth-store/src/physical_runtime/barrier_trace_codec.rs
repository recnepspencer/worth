//! Zero-dependency line codec for [`PhysicalBarrierEvent`] (avoids `serde_json` in `physical_runtime`).
use super::PhysicalBarrierEvent;

fn opt(v: Option<u64>) -> String {
    v.map_or_else(|| "-".to_owned(), |n| n.to_string())
}

#[cfg(feature = "certification-test-authority")]
fn parse_opt(s: &str) -> Option<Option<u64>> {
    if s == "-" {
        Some(None)
    } else {
        s.parse::<u64>().ok().map(Some)
    }
}

impl PhysicalBarrierEvent {
    pub fn to_json_line(&self) -> String {
        match self {
            Self::WalGroupFlushed { end_lsn } => format!("WalGroupFlushed {end_lsn}"),
            Self::RootManifestReplaced { root_generation } => {
                format!("RootManifestReplaced {root_generation}")
            }
            Self::CommittedRootAdvanced { root_generation } => {
                format!("CommittedRootAdvanced {root_generation}")
            }
            Self::CheckpointSealed {
                root_generation,
                covered_end_lsn,
            } => format!("CheckpointSealed {root_generation} {covered_end_lsn}"),
            Self::PinAcquired {
                pin,
                parent,
                root_generation,
            } => format!("PinAcquired {pin} {} {root_generation}", opt(*parent)),
            Self::PinLoanAcquired { pin } => format!("PinLoanAcquired {pin}"),
            Self::PinLoanReleased { pin } => format!("PinLoanReleased {pin}"),
            Self::PinExpiring { pin } => format!("PinExpiring {pin}"),
            Self::PinExpired { pin } => format!("PinExpired {pin}"),
            Self::PinsRestored { live_pins } => format!("PinsRestored {live_pins}"),
            Self::ReclaimIntentDurable {
                arena,
                offset,
                length,
                source_root,
                candidate_root,
            } => format!(
                "ReclaimIntentDurable {arena} {offset} {length} {source_root} {candidate_root}"
            ),
            Self::FreeSpaceRootPublished {
                arena,
                offset,
                length,
                root_generation,
            } => format!("FreeSpaceRootPublished {arena} {offset} {length} {root_generation}"),
            Self::ReclaimCompleteDurable {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } => format!(
                "ReclaimCompleteDurable {arena} {offset} {length} {root_generation} {fence_seq}"
            ),
            Self::WritebackClaimed {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } => format!("WritebackClaimed {arena} {offset} {length} {root_generation} {fence_seq}"),
            Self::WritebackCompleted {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } => format!(
                "WritebackCompleted {arena} {offset} {length} {root_generation} {fence_seq}"
            ),
            Self::WritebackFenceBlocked {
                arena,
                offset,
                length,
                overlapping,
            } => format!("WritebackFenceBlocked {arena} {offset} {length} {overlapping}"),
            Self::WritebackFenceDrained {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } => format!(
                "WritebackFenceDrained {arena} {offset} {length} {root_generation} {fence_seq}"
            ),
            Self::ExtentAdmittedToAllocator {
                arena,
                offset,
                length,
                root_generation,
                fence_seq,
            } => format!(
                "ExtentAdmittedToAllocator {arena} {offset} {length} {root_generation} {fence_seq}"
            ),
            Self::CandidateExtentCancelled {
                arena,
                offset,
                length,
                resolution_lsn,
            } => format!("CandidateExtentCancelled {arena} {offset} {length} {resolution_lsn}"),
            Self::StaleWritebackRefused {
                arena,
                offset,
                length,
                attempted_root_gen,
                attempted_fence_seq,
            } => format!(
                "StaleWritebackRefused {arena} {offset} {length} {attempted_root_gen} {attempted_fence_seq}"
            ),
            Self::RecoveryStage {
                stage,
                root_generation,
            } => format!("RecoveryStage {stage} {root_generation}"),
            #[cfg(feature = "certification-test-authority")]
            Self::HistoryPrefixRetired { commit_id } => format!("HistoryPrefixRetired {commit_id}"),
            #[cfg(feature = "certification-test-authority")]
            Self::RetainedBasisTokenIssued { commit_id } => {
                format!("RetainedBasisTokenIssued {commit_id}")
            }
            #[cfg(feature = "certification-test-authority")]
            Self::CursorResumed { commit_id } => format!("CursorResumed {commit_id}"),
            #[cfg(feature = "certification-test-authority")]
            Self::CursorResumeRefused { commit_id } => format!("CursorResumeRefused {commit_id}"),
            #[cfg(feature = "certification-test-authority")]
            Self::CursorLoanReleased { commit_id } => format!("CursorLoanReleased {commit_id}"),
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub fn from_json_line(line: &str) -> Option<Self> {
        let p: Vec<&str> = line.split_whitespace().collect();
        let u = |i: usize| p.get(i)?.parse::<u64>().ok();
        match *p.first()? {
            "WalGroupFlushed" => Some(Self::WalGroupFlushed { end_lsn: u(1)? }),
            "RootManifestReplaced" => Some(Self::RootManifestReplaced {
                root_generation: u(1)?,
            }),
            "CommittedRootAdvanced" => Some(Self::CommittedRootAdvanced {
                root_generation: u(1)?,
            }),
            "CheckpointSealed" => Some(Self::CheckpointSealed {
                root_generation: u(1)?,
                covered_end_lsn: u(2)?,
            }),
            "PinAcquired" => Some(Self::PinAcquired {
                pin: u(1)?,
                parent: parse_opt(p.get(2)?)?,
                root_generation: u(3)?,
            }),
            "PinLoanAcquired" => Some(Self::PinLoanAcquired { pin: u(1)? }),
            "PinLoanReleased" => Some(Self::PinLoanReleased { pin: u(1)? }),
            "PinExpiring" => Some(Self::PinExpiring { pin: u(1)? }),
            "PinExpired" => Some(Self::PinExpired { pin: u(1)? }),
            "PinsRestored" => Some(Self::PinsRestored {
                live_pins: usize::try_from(u(1)?).ok()?,
            }),
            "ReclaimIntentDurable" => Some(Self::ReclaimIntentDurable {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                source_root: u(4)?,
                candidate_root: u(5)?,
            }),
            "FreeSpaceRootPublished" => Some(Self::FreeSpaceRootPublished {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                root_generation: u(4)?,
            }),
            "ReclaimCompleteDurable" => Some(Self::ReclaimCompleteDurable {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                root_generation: u(4)?,
                fence_seq: u(5)?,
            }),
            "WritebackClaimed" => Some(Self::WritebackClaimed {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                root_generation: u(4)?,
                fence_seq: u(5)?,
            }),
            "WritebackCompleted" => Some(Self::WritebackCompleted {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                root_generation: u(4)?,
                fence_seq: u(5)?,
            }),
            "WritebackFenceBlocked" => Some(Self::WritebackFenceBlocked {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                overlapping: u32::try_from(u(4)?).ok()?,
            }),
            "WritebackFenceDrained" => Some(Self::WritebackFenceDrained {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                root_generation: u(4)?,
                fence_seq: u(5)?,
            }),
            "ExtentAdmittedToAllocator" => Some(Self::ExtentAdmittedToAllocator {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                root_generation: u(4)?,
                fence_seq: u(5)?,
            }),
            "CandidateExtentCancelled" => Some(Self::CandidateExtentCancelled {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                resolution_lsn: u(4)?,
            }),
            "StaleWritebackRefused" => Some(Self::StaleWritebackRefused {
                arena: u(1)?,
                offset: u(2)?,
                length: u(3)?,
                attempted_root_gen: u(4)?,
                attempted_fence_seq: u(5)?,
            }),
            "RecoveryStage" => Some(Self::RecoveryStage {
                stage: (*p.get(1)?).to_owned(),
                root_generation: u(2)?,
            }),
            "HistoryPrefixRetired" => Some(Self::HistoryPrefixRetired { commit_id: u(1)? }),
            "RetainedBasisTokenIssued" => Some(Self::RetainedBasisTokenIssued { commit_id: u(1)? }),
            "CursorResumed" => Some(Self::CursorResumed { commit_id: u(1)? }),
            "CursorResumeRefused" => Some(Self::CursorResumeRefused { commit_id: u(1)? }),
            "CursorLoanReleased" => Some(Self::CursorLoanReleased { commit_id: u(1)? }),
            _ => None,
        }
    }
}
