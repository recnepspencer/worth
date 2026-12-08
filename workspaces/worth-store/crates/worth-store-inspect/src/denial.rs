use std::{fmt, io};

use serde::Serialize;
use worth_store_physical_format::{wal_frame::WalFrameV1Denial, DurableFrameDenial};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InspectionDenialKind {
    UnsupportedFormatVersion,
    UntrustedMedia,
    MediaChanged,
    MissingArtifact,
    DamagedArtifact,
    MemoryLimit,
    InvalidCursor,
    InvalidManifestSelection,
    Io,
}

#[derive(Debug)]
pub struct InspectionDenial {
    kind: InspectionDenialKind,
    subject: &'static str,
    source: Option<io::Error>,
}

impl InspectionDenial {
    pub(crate) const fn new(kind: InspectionDenialKind, subject: &'static str) -> Self {
        Self {
            kind,
            subject,
            source: None,
        }
    }

    pub(crate) fn io(subject: &'static str, source: io::Error) -> Self {
        let kind = match source.kind() {
            io::ErrorKind::NotFound => InspectionDenialKind::MissingArtifact,
            io::ErrorKind::UnexpectedEof => InspectionDenialKind::MediaChanged,
            _ => InspectionDenialKind::Io,
        };
        Self {
            kind,
            subject,
            source: Some(source),
        }
    }

    pub(crate) const fn damaged(subject: &'static str) -> Self {
        Self::new(InspectionDenialKind::DamagedArtifact, subject)
    }

    pub(crate) const fn memory(subject: &'static str) -> Self {
        Self::new(InspectionDenialKind::MemoryLimit, subject)
    }

    pub(crate) const fn frame(subject: &'static str, denial: DurableFrameDenial) -> Self {
        match denial {
            DurableFrameDenial::UnsupportedStoreFormatVersion { .. }
            | DurableFrameDenial::UnsupportedSchema(_)
            | DurableFrameDenial::UnsupportedFormat(_) => {
                Self::new(InspectionDenialKind::UnsupportedFormatVersion, subject)
            }
            _ => Self::damaged(subject),
        }
    }

    pub(crate) const fn wal(denial: WalFrameV1Denial) -> Self {
        match denial {
            WalFrameV1Denial::UnsupportedStoreFormatVersion { .. }
            | WalFrameV1Denial::UnsupportedVersion(_) => Self::new(
                InspectionDenialKind::UnsupportedFormatVersion,
                "wal_segment",
            ),
            _ => Self::damaged("wal_segment"),
        }
    }

    pub const fn kind(&self) -> InspectionDenialKind {
        self.kind
    }

    pub const fn subject(&self) -> &'static str {
        self.subject
    }
}

impl fmt::Display for InspectionDenial {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:?} ({})", self.kind, self.subject)
    }
}

impl std::error::Error for InspectionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|source| source as _)
    }
}
