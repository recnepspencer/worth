use std::sync::Arc;

use super::WorthQueryReadmissionEvidence;

#[must_use = "readmission denial retains the yielded run capability"]
pub struct ReadmissionDenied<Kind, Yielded> {
    kind: Kind,
    detail: Arc<str>,
    yielded: Yielded,
    evidence: WorthQueryReadmissionEvidence,
}

impl<Kind: Copy, Yielded> ReadmissionDenied<Kind, Yielded> {
    pub(super) fn new(
        kind: Kind,
        detail: impl Into<Arc<str>>,
        yielded: Yielded,
        evidence: WorthQueryReadmissionEvidence,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
            yielded,
            evidence,
        }
    }

    pub const fn kind(&self) -> Kind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub const fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        self.evidence
    }

    pub fn into_yielded(self) -> Yielded {
        self.yielded
    }
}

impl<Kind, Yielded> std::fmt::Display for ReadmissionDenied<Kind, Yielded> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Readmission denied.")
    }
}

impl<Kind, Yielded> std::fmt::Debug for ReadmissionDenied<Kind, Yielded> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadmissionDenied")
            .finish_non_exhaustive()
    }
}

impl<Kind, Yielded> std::error::Error for ReadmissionDenied<Kind, Yielded> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
