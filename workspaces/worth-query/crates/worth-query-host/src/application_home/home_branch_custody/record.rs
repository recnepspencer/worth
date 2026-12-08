//! The canonical frame of one custody record.
use super::import_vocabulary::{
    HomeReviewImport, MAXIMUM_IMPORTED_COMMITS, MAXIMUM_IMPORTED_RESOLUTIONS,
};
use super::undo_history::{HomeRedoTip, HomeUndoStep};
use super::vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCommitProvenanceKind, HomeCustodyPrincipal,
    HomePromotionIntent, HomeReviewCandidate, HomeReviewChoice, HomeReviewId, HomeReviewOpening,
    MAXIMUM_TEXT_BYTES,
};
use super::wire::Frame;
use sha2::{Digest, Sha256};
use worth_foundational::facade::HomeIdentity;
use worth_runtime_world::facade::PinId;

pub(super) const MAGIC: &[u8; 8] = b"WRTHBRCU";
pub(super) const VERSION: u16 = 8;
mod payload;
use payload::emit;
const HEADER_BYTES: usize = MAGIC.len() + 2 + 16 + 8 + 8;
pub(super) const CHECKSUM_BYTES: usize = 32;

/// The most a frame holds: an imported review's opening, audit, sides and
/// authored commits.
pub(super) const MAXIMUM_FRAME_BYTES: u64 = (HEADER_BYTES
    + CHECKSUM_BYTES
    + 7 * (4 + MAXIMUM_TEXT_BYTES)
    + (6 + HomeReviewChoice::MAX_BYTES) * MAXIMUM_IMPORTED_RESOLUTIONS
    + 8 * MAXIMUM_IMPORTED_COMMITS
    + 512) as u64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum CustodyRecord {
    ReviewOpened {
        opening: HomeReviewOpening,
        /// What keeps the history the review reads until it settles.
        frontier_pin: PinId,
    },
    /// A review opened from an archive, with the audit of its import.
    ReviewImported {
        opening: HomeReviewOpening,
        /// What keeps the history the review reads until it settles.
        frontier_pin: PinId,
        import: HomeReviewImport,
        audit: HomeBranchAudit,
    },
    ReviewResolved {
        review: HomeReviewId,
        revision: u64,
        conflict: u32,
        choice: HomeReviewChoice,
        author: HomeCustodyPrincipal,
    },
    ReviewSealed {
        review: HomeReviewId,
        revision: u64,
        digest: [u8; 32],
        author: HomeCustodyPrincipal,
    },
    ReviewSubmitted {
        review: HomeReviewId,
        revision: u64,
        author: HomeCustodyPrincipal,
    },
    ReviewMaterialized {
        review: HomeReviewId,
        revision: u64,
        candidate: HomeReviewCandidate,
        digest: [u8; 32],
    },
    ReviewCancelled {
        review: HomeReviewId,
        revision: u64,
    },
    SettlementBegun {
        review: HomeReviewId,
        revision: u64,
        key: [u8; 32],
        expected_revision: u64,
        approver: HomeCustodyPrincipal,
    },
    SettlementLanded {
        review: HomeReviewId,
        revision: u64,
        commit: u64,
        audit: HomeBranchAudit,
    },
    SettlementVoided {
        review: HomeReviewId,
    },
    PromotionAllocated(HomePromotionIntent),
    PromotionBegun {
        promotion: u64,
        promoter: HomeCustodyPrincipal,
    },
    PromotionLanded {
        promotion: u64,
        revision: u64,
        commit: u64,
    },
    PromotionVoided {
        promotion: u64,
    },
    /// The import certainly did not land; the key may settle again.
    PromotionReleased {
        promotion: u64,
    },
    Provenance(HomeCommitProvenance),
    /// The branch's history is read for what made its commits through `revision`.
    ProvenanceReconciled {
        branch: u64,
        revision: u64,
    },
    Audit(HomeBranchAudit),
    NavigationAudit {
        incarnation: u64,
        revision: u64,
        audit: HomeBranchAudit,
    },
    /// What one undo of a workspace commit reverses, and its label.
    UndoStepRecorded(HomeUndoStep),
    /// The tip a rewound workspace can redo to, pinned before it moved off it.
    RedoTipPinned {
        branch: u64,
        tip: HomeRedoTip,
    },
    RedoTipReleased {
        branch: u64,
    },
}

impl CustodyRecord {
    pub(super) const fn audit(&self) -> Option<&HomeBranchAudit> {
        match self {
            Self::ReviewImported { audit, .. }
            | Self::SettlementLanded { audit, .. }
            | Self::NavigationAudit { audit, .. }
            | Self::Audit(audit) => Some(audit),
            _ => None,
        }
    }
}

pub(super) fn digest(frame: &[u8]) -> [u8; 32] {
    Sha256::digest(frame).into()
}

pub(super) fn encode(
    home: HomeIdentity,
    position: u64,
    audit_count: u64,
    record: &CustodyRecord,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(encoded_size(home, position, audit_count, record));
    emit(
        home,
        position,
        audit_count,
        record,
        &mut Frame::Write(&mut bytes),
    );
    let checksum = Sha256::digest(&bytes);
    bytes.extend_from_slice(&checksum);
    bytes
}

pub(super) fn encoded_size(
    home: HomeIdentity,
    position: u64,
    audit_count: u64,
    record: &CustodyRecord,
) -> usize {
    let mut size = 0;
    emit(
        home,
        position,
        audit_count,
        record,
        &mut Frame::Measure(&mut size),
    );
    size + CHECKSUM_BYTES
}

pub(super) fn audit_digest(audit: &HomeBranchAudit) -> [u8; 32] {
    let mut bytes = Vec::new();
    encode_audit(audit, &mut Frame::Write(&mut bytes));
    digest(&bytes)
}

pub(super) fn encode_audit(audit: &HomeBranchAudit, out: &mut Frame<'_>) {
    out.principal(&audit.principal);
    out.text(&audit.operation);
    out.text(&audit.branch);
    out.optional_u64(audit.revision);
    out.tag(u8::from(audit.refusal.is_some()));
    out.text(audit.refusal.as_deref().unwrap_or(""));
}

pub(super) fn encode_import(import: &HomeReviewImport, out: &mut Frame<'_>) {
    out.bytes(&import.archive);
    out.bytes(&import.root);
    out.bytes(&(import.commits.len() as u32).to_le_bytes());
    import.commits.iter().for_each(|commit| out.u64(*commit));
    out.bytes(&import.digest);
    out.bytes(&(import.resolutions.len() as u32).to_le_bytes());
    for (conflict, side) in &import.resolutions {
        out.bytes(&conflict.to_le_bytes());
        out.choice(side);
    }
}

pub(super) fn encode_opening(opening: &HomeReviewOpening, out: &mut Frame<'_>) {
    for value in [
        opening.target_branch,
        opening.target_revision,
        opening.target_commit,
        opening.source_branch,
        opening.source_revision,
        opening.source_commit,
    ] {
        out.u64(value);
    }
    out.bytes(&opening.conflicts.to_le_bytes());
    out.principal(&opening.proposer);
    out.bytes(&opening.request_key);
    out.tag(u8::from(opening.sealed.is_some()));
    out.bytes(&opening.sealed.unwrap_or([0; 32]));
}

pub(super) fn encode_intent(intent: &HomePromotionIntent, out: &mut Frame<'_>) {
    for value in [
        intent.fork,
        intent.fork_branch,
        intent.fork_revision,
        intent.fork_commit,
        intent.target_branch,
        intent.expected_revision,
    ] {
        out.u64(value);
    }
    out.bytes(&intent.options);
    out.principal(&intent.principal);
}

pub(super) const fn kind_tag(kind: HomeCommitProvenanceKind) -> u8 {
    match kind {
        HomeCommitProvenanceKind::Merge => 0,
        HomeCommitProvenanceKind::CherryPick => 1,
        HomeCommitProvenanceKind::Revert => 2,
        HomeCommitProvenanceKind::Promote => 3,
        HomeCommitProvenanceKind::Reapply => 4,
    }
}
