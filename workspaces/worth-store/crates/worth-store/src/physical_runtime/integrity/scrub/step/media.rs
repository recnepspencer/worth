use crate::physical_runtime::cache::staging::OperationAllocationGrant;
use std::{io, num::NonZeroU64, ops::Deref};
use worth_store_physical_backend::{
    ArtifactDirectoryScan, ArtifactTreeDirectory, ArtifactTreeFailureKind, ArtifactTreeFile,
    InspectionSourceVersion, QualifiedFilesystemMedia, ReadOnlyArtifactTree,
};
use worth_store_physical_format::{
    wal::{WalSegmentArtifactIdentity, WalSegmentGeneration, WalSegmentId},
    PhysicalArtifactReadRange, PhysicalArtifactReadTarget as Target,
};

use super::{
    IntegrityFinding, PhysicalArtifactScope, PhysicalByteRange, PhysicalIntegrityRejection,
    ScrubStepDenial as Denial, ScrubStepReport, StepLimit,
};
use crate::physical_runtime::{
    record_serving::{
        frames::{artifact_tree::layout::RecordArtifactDirectories, RecordFramePorts},
        CanonicalRecordReadPort,
    },
    PhysicalWorkSettlementEvidence,
};
use worth_store_physical_format::integrity::{
    IndeterminatePhysicalIntegrityCause, IndeterminatePhysicalIntegrityPosture,
    UnknownPhysicalIntegrityCause, UnknownPhysicalIntegrityPosture,
};

pub(in crate::physical_runtime) struct LiveScrubMedia<'a> {
    pub media: &'a QualifiedFilesystemMedia,
    pub read: CanonicalRecordReadPort,
    pub frames: &'a RecordFramePorts,
    pub wal: &'a crate::physical_runtime::durability::PhysicalWalAppendPort,
}

pub(super) enum ScrubMedia<'a> {
    Live(&'a LiveScrubMedia<'a>),
    Directory(&'a ReadOnlyArtifactTree),
}

pub(super) enum Window {
    StepFull,
    Rejected,
    Bytes(WindowBytes, Option<InspectionSourceVersion>),
}

pub(super) struct WindowBytes {
    bytes: Box<[u8]>,
    _allocation: Option<OperationAllocationGrant>,
}

impl Deref for WindowBytes {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.bytes
    }
}

impl ScrubMedia<'_> {
    pub(super) fn length(&self, target: Target) -> Result<Option<u64>, Denial> {
        let file = artifact(target);
        match self {
            Self::Live(live) => match live.media.artifact_tree().file_length(&file) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == ArtifactTreeFailureKind::Absent => Ok(None),
                Err(error) => Err(Denial::Media(error)),
            },
            Self::Directory(media) => match media.file_length(&file) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(Denial::Directory(error)),
            },
        }
    }

    pub(super) fn wal_names(&self) -> Result<Option<ArtifactDirectoryScan>, Denial> {
        let directory = wal_directory();
        match self {
            Self::Live(_) => unreachable!("live WAL discovery uses the settled inventory"),
            Self::Directory(media) => match media.scan(&directory) {
                Ok(names) => Ok(Some(names)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(Denial::Directory(error)),
            },
        }
    }

    pub(super) fn read(
        &self,
        target: Target,
        scope: PhysicalArtifactScope,
        range: PhysicalByteRange,
        limit: &mut StepLimit,
        report: &mut ScrubStepReport,
    ) -> Result<Window, Denial> {
        let length = u32::try_from(range.length()).map_err(|_| Denial::InvalidArtifactLength {
            bytes: range.length(),
        })?;
        if !limit.fund(u64::from(length))? {
            return Ok(Window::StepFull);
        }
        let result = match self {
            Self::Live(live) => live.acquire(target, range, length)?,
            Self::Directory(media) => {
                let mut bytes = vec![0; length as usize].into_boxed_slice();
                match media.read_at(&artifact(target), range.offset(), &mut bytes) {
                    Ok((actual, version)) => Acquisition::Observed {
                        bytes: WindowBytes {
                            bytes,
                            _allocation: None,
                        },
                        actual,
                        version: Some(version),
                        stable: true,
                    },
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Acquisition::Absent,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                        return Err(Denial::SourceChanged)
                    }
                    Err(error) => return Err(Denial::Directory(error)),
                }
            }
        };
        let rejection = match result {
            Acquisition::Absent => {
                PhysicalIntegrityRejection::Unknown(UnknownPhysicalIntegrityPosture::new(
                    scope,
                    UnknownPhysicalIntegrityCause::ExpectedArtifactAbsent,
                ))
            }
            Acquisition::Observed {
                bytes,
                actual,
                stable,
                version,
            } => {
                report.bytes_read += actual;
                if stable && actual == range.length() {
                    return Ok(Window::Bytes(bytes, version));
                }
                let cause = if stable {
                    IndeterminatePhysicalIntegrityCause::StableRangeNotProven
                } else {
                    IndeterminatePhysicalIntegrityCause::SourceChangedDuringInspection
                };
                PhysicalIntegrityRejection::Indeterminate(
                    IndeterminatePhysicalIntegrityPosture::new(
                        scope,
                        cause,
                        PhysicalByteRange::new(range.offset(), actual).ok(),
                    ),
                )
            }
        };
        report.findings.push(IntegrityFinding {
            artifact: target,
            rejection,
        });
        Ok(Window::Rejected)
    }
}

enum Acquisition {
    Absent,
    Observed {
        bytes: WindowBytes,
        actual: u64,
        version: Option<InspectionSourceVersion>,
        stable: bool,
    },
}

impl LiveScrubMedia<'_> {
    fn acquire(
        &self,
        target: Target,
        range: PhysicalByteRange,
        length: u32,
    ) -> Result<Acquisition, Denial> {
        let allocation = self
            .frames
            .begin_operation(
                crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope::Scrub,
                NonZeroU64::new(u64::from(length)).expect("a physical byte range is nonempty"),
            )
            .map_err(|_| Denial::Allocation)?;
        let command = PhysicalArtifactReadRange::new(target, range.offset(), length).ok_or(
            Denial::InvalidArtifactLength {
                bytes: range.length(),
            },
        )?;
        match self
            .read
            .inspect(command, vec![0; length as usize].into_boxed_slice())
            .map_err(Denial::ReadDeferred)?
        {
            PhysicalWorkSettlementEvidence::Inspection {
                physical,
                bytes,
                completion,
            } => Ok(Acquisition::Observed {
                bytes: WindowBytes {
                    bytes,
                    _allocation: Some(allocation),
                },
                actual: physical.completed_bytes(),
                version: physical.source_version().cloned(),
                stable: physical.stable() && completion.is_bound(),
            }),
            PhysicalWorkSettlementEvidence::InspectionDenied(error)
                if error.kind() == ArtifactTreeFailureKind::Absent =>
            {
                Ok(Acquisition::Absent)
            }
            PhysicalWorkSettlementEvidence::InspectionDenied(error) => Err(Denial::Media(error)),
            _ => Err(Denial::SourceChanged),
        }
    }
}

fn wal_directory() -> ArtifactTreeDirectory {
    ArtifactTreeDirectory::families()
        .child("wal")
        .expect("canonical WAL directory")
}

fn artifact(target: Target) -> ArtifactTreeFile {
    match target {
        Target::Record(file) => RecordArtifactDirectories::shared().artifact(file),
        Target::Wal(identity) => {
            let name = WalSegmentArtifactIdentity::new(
                WalSegmentId::new(identity.segment().get()).expect("canonical segment"),
                WalSegmentGeneration::new(identity.generation().get())
                    .expect("canonical generation"),
            )
            .file_name();
            wal_directory().file(name).expect("canonical WAL name")
        }
        _ => unreachable!("the pass walks records and WAL"),
    }
}
