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
