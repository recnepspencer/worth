//! What the custody catalog records, as its callers read it back.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_runtime_world::facade::PinId;

/// Text recorded for one principal or name is bounded, so one frame is.
pub(crate) const MAXIMUM_TEXT_BYTES: usize = 256;

/// Who acted: the issuer and subject of an authenticated principal.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HomeCustodyPrincipal {
    issuer: String,
    subject: String,
}

impl HomeCustodyPrincipal {
    pub fn new(issuer: String, subject: String) -> Self {
        Self { issuer, subject }
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub(crate) fn fits(&self) -> bool {
        self.issuer.len() <= MAXIMUM_TEXT_BYTES && self.subject.len() <= MAXIMUM_TEXT_BYTES
    }
}

/// A review's identity inside its Home: the position that opened it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HomeReviewId(pub(super) u64);

impl HomeReviewId {
    pub const fn ordinal(self) -> u64 {
        self.0
    }

    /// The review a caller names by an ordinal it was given. Unknown ones refuse
    /// where they are read.
    pub const fn from_ordinal(ordinal: u64) -> Self {
        Self(ordinal)
    }
}

/// The exact heads a review merges, pinned when it opened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeReviewOpening {
    pub target_branch: u64,
    pub target_revision: u64,
    pub target_commit: u64,
    pub source_branch: u64,
    pub source_revision: u64,
    pub source_commit: u64,
    /// How many conflicts the unresolved draft holds, in its canonical order.
    pub conflicts: u32,
    pub proposer: HomeCustodyPrincipal,
    /// The proposer's key: opening again under it returns this review.
    pub request_key: [u8; 32],
    /// The sealed draft's digest, where nothing conflicted.
    pub sealed: Option<[u8; 32]>,
}

pub use super::session_state::HomeReviewPhase;

/// An approval of one review: under which key, by whom, and where it landed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeReviewSettlement {
    pub key: [u8; 32],
    pub approver: HomeCustodyPrincipal,
    /// The target revision the approval expected.
    pub expected_revision: u64,
    /// The revision and commit it reached, once settled.
    pub landed: Option<(u64, u64)>,
    pub(crate) audit_digest: Option<[u8; 32]>,
}

/// The settled candidate held by a review until it settles or is cancelled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HomeReviewCandidate {
    pub review_branch: u64,
    pub review_branch_head: u64,
    pub branch_revision: u64,
    pub(crate) frontier_pin: PinId,
}

impl HomeReviewCandidate {
    pub(crate) fn fits(self, opening: &HomeReviewOpening) -> bool {
        self.review_branch != opening.target_branch
            && self.review_branch != opening.source_branch
            && self.review_branch_head != opening.target_commit
            && self.review_branch_head != opening.source_commit
    }
}

#[derive(Clone, Debug)]
pub struct HomeReviewEntry {
    pub id: HomeReviewId,
    pub opening: Arc<HomeReviewOpening>,
    /// What keeps the history this review reads until it settles.
    pub frontier_pin: PinId,
    pub phase: HomeReviewPhase,
    /// Advances with every transition; each transition names the one it saw.
    pub revision: u64,
    /// The chosen side of each resolved conflict, by its canonical index.
    pub resolutions: BTreeMap<u32, HomeReviewChoice>,
    /// The sealed draft's digest, updated when it binds a settled candidate.
    pub digest: Option<[u8; 32]>,
    pub candidate: Option<HomeReviewCandidate>,
    /// Everyone who shaped the reviewed packet: its proposer, and whoever
    /// resolved one of its conflicts, sealed it or submitted it.
    pub authors: BTreeSet<HomeCustodyPrincipal>,
    pub settlement: Option<HomeReviewSettlement>,
}

/// The destination's identity for one promotion.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HomePromotionKey(pub [u8; 32]);

/// What a promotion takes from which fork, into which branch, at which revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomePromotionIntent {
    pub fork: u64,
    pub fork_branch: u64,
    pub fork_revision: u64,
    pub fork_commit: u64,
    pub target_branch: u64,
    pub expected_revision: u64,
    /// The digest of how the promotion merges.
    pub options: [u8; 32],
    pub principal: HomeCustodyPrincipal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HomePromotionFate {
    Allocated,
    /// The import began; its fate is the target's to tell.
    Settling,
    Settled {
        revision: u64,
        commit: u64,
    },
    NotCommitted,
}

#[derive(Clone, Debug)]
pub struct HomePromotionEntry {
    /// The position that allocated it.
    pub ordinal: u64,
    pub key: HomePromotionKey,
    pub intent: Arc<HomePromotionIntent>,
    pub fate: HomePromotionFate,
    /// Who began its latest import.
    pub promoter: Option<HomeCustodyPrincipal>,
}

/// What made a commit, beside a direct write.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HomeCommitProvenanceKind {
    Merge,
    CherryPick,
    Revert,
    Promote,
    /// An undone merge, applied again under new identities.
    Reapply,
}

/// One settled commit and the commit it came from: a merged head, a picked or
/// reverted commit, a promoted fork head, or a reapplied undo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HomeCommitProvenance {
    pub branch: u64,
    pub revision: u64,
    pub commit: u64,
    pub kind: HomeCommitProvenanceKind,
    pub origin: u64,
}

/// One principal-attributed branch operation, settled or refused. What the
/// operation and refusal codes mean is the host's.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeBranchAudit {
    pub principal: HomeCustodyPrincipal,
    pub operation: String,
    pub branch: String,
    pub revision: Option<u64>,
    pub refusal: Option<String>,
}

impl HomeBranchAudit {
    pub(crate) fn fits(&self) -> bool {
        self.principal.fits()
            && [
                Some(&self.operation),
                Some(&self.branch),
                self.refusal.as_ref(),
            ]
            .into_iter()
            .flatten()
            .all(|text| text.len() <= MAXIMUM_TEXT_BYTES)
    }
}

/// A bounded application-owned resolution encoding. Custody preserves the
/// exact bytes and their author without interpreting Query's choices.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeReviewChoice(Arc<[u8]>);

impl HomeReviewChoice {
    pub(super) const MAX_BYTES: usize = 4096;

    pub fn new(bytes: &[u8]) -> Option<Self> {
        (1..=Self::MAX_BYTES)
            .contains(&bytes.len())
            .then(|| Self(bytes.into()))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}
