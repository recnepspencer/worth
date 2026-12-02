//! View DTOs for Semantic Git branches, previews, durable reviews, and DAG history.
use worth_query_host::facade::branches::{CommitId, MergeReview, MergeReviewId};

#[derive(Clone, Debug)]
pub struct BranchInfo {
    pub name: String,
    pub revision: u64,
    pub commit_generation: u64,
    pub serving: bool,
}

/// A branch with its protection rules and Query-obligation custody.
#[derive(Clone, Debug)]
pub struct BranchRow {
    pub info: BranchInfo,
    pub protected: bool,
    pub forbids_direct_writes: bool,
    pub forbids_delete: bool,
    pub requires_merge_ability: bool,
    pub requires_review_packet: bool,
    pub protection_epoch: u64,
    pub open_obligations: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolicyBadge {
    FailOnConflict,
    MonotonicCounter,
    AdditiveSet,
    Custom,
}

impl PolicyBadge {
    pub const fn label(self) -> &'static str {
        match self {
            Self::FailOnConflict => "FailOnConflict",
            Self::MonotonicCounter => "MonotonicCounter",
            Self::AdditiveSet => "AdditiveSet",
            Self::Custom => "Custom",
        }
    }
}

/// One MonotonicCounter field across a merge: `merged = base + ours + theirs`.
#[derive(Clone, Debug)]
pub struct CounterSumView {
    /// The value at the merge base.
    pub base: i64,
    /// The target branch's delta since the base, not its total.
    pub ours: i64,
    /// The source branch's delta since the base, not its total.
    pub theirs: i64,
    /// The merged value.
    pub merged: i64,
}

impl CounterSumView {
    /// Which branch moved the counter since the base: both only when each
    /// side has its own non-zero delta.
    pub const fn origin(&self) -> ChangeOrigin {
        match (self.ours != 0, self.theirs != 0) {
            (true, true) => ChangeOrigin::Both,
            (true, false) => ChangeOrigin::Target,
            _ => ChangeOrigin::Source,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FieldDiffRow {
    pub field: String,
    pub policy: PolicyBadge,
    pub base: Option<String>,
    pub ours: String,
    pub theirs: String,
    pub merged: Option<String>,
    pub counter_sum: Option<CounterSumView>,
    pub is_conflict: bool,
}

#[derive(Clone, Debug)]
pub struct EntityDiffCard {
    pub kind: String,
    pub key: String,
    pub change_label: String,
    pub fields: Vec<FieldDiffRow>,
}

/// The gutter sign of one diff line: unchanged context, removed or added.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineSign {
    Context,
    Removed,
    Added,
}

/// Which branch made a change: the target, the source, or both since the base.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeOrigin {
    Target,
    Source,
    Both,
}

#[derive(Clone, Debug)]
pub struct EdgeDiffRow {
    pub relation: String,
    /// The entity kind of `from`, so an edge joins its record's hunk.
    pub from_kind: String,
    pub from: String,
    pub to: String,
    pub change_label: String,
    pub sign: LineSign,
    pub policy: Option<PolicyBadge>,
}

#[derive(Clone, Debug)]
pub struct ConflictCard {
    pub index: usize,
    pub kind: String,
    pub subject: String,
    /// `(kind, key)` of the record a field or lifecycle conflict is about.
    pub entity: Option<(String, String)>,
    /// The column of a field conflict.
    pub field: Option<String>,
    pub detail: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub is_field_resolvable: bool,
}

#[derive(Clone, Debug)]
pub struct MergePreviewView {
    pub target: String,
    pub target_rev: u64,
    pub source: String,
    pub source_rev: u64,
    pub already_current: bool,
    pub entities: Vec<EntityDiffCard>,
    pub edges: Vec<EdgeDiffRow>,
    pub conflicts: Vec<ConflictCard>,
    pub review_token: Option<MergeReview>,
}

/// Which comparison of two branches the inspector shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DiffMode {
    /// The 3-way `preview_merge` of source into target.
    #[default]
    MergePreview,
    /// The 2-branch net `diff` from target to source.
    RawDiff,
}

impl DiffMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::MergePreview => "Merge Preview",
            Self::RawDiff => "Raw Diff",
        }
    }
}

/// The public net `diff` from one branch head to another, folded per record.
#[derive(Clone, Debug)]
pub struct RawDiffView {
    pub from: String,
    pub from_rev: u64,
    pub to: String,
    pub to_rev: u64,
    pub entities: Vec<EntityDiffCard>,
    pub edges: Vec<EdgeDiffRow>,
}

/// A durable merge review as its Home holds it now, re-read for the
/// current principal on every refresh.
#[derive(Clone, Debug)]
pub struct ReviewView {
    pub review: MergeReviewId,
    pub status: ReviewStatus,
    /// The next conflict an open session still needs a side for.
    pub next_conflict: Option<ConflictCard>,
    /// The sealed review packet, once the session is sealed.
    pub packet: Option<Result<PacketView, String>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReviewStatus {
    Open { session_revision: u64 },
    Sealed { session_revision: u64 },
    Proposed,
    Settled { revision: u64 },
    Cancelled,
}

impl ReviewStatus {
    /// The one-word phase, for a compact pill.
    pub const fn phase(&self) -> &'static str {
        match self {
            Self::Open { .. } => "Open",
            Self::Sealed { .. } => "Sealed",
            Self::Proposed => "Proposed",
            Self::Settled { .. } => "Settled",
            Self::Cancelled => "Cancelled",
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Open { session_revision } => format!("MergeSession · Open @r{session_revision}"),
            Self::Sealed { session_revision } => format!("MergeSession · Sealed @r{session_revision}"),
            Self::Proposed => "MergeProposal · Proposed".into(),
            Self::Settled { revision } => format!("Settled at target revision {revision}"),
            Self::Cancelled => "Cancelled".into(),
        }
    }
}

impl ReviewView {
    /// `Review #3 · Open`: the number a caller keeps, never a Debug wrapper.
    pub fn pill_label(&self) -> String {
        format!("Review #{} · {}", self.review.ordinal(), self.status.phase())
    }
}

/// What the approver of a sealed review is shown.
#[derive(Clone, Debug)]
pub struct PacketView {
    pub digest_hex: String,
    pub merge_bases: usize,
    pub changes: usize,
    pub resolved_conflicts: usize,
}

#[derive(Clone, Debug)]
pub struct HistoryCommitRow {
    pub commit_id: CommitId,
    pub ordinal: u64,
    pub generation: u64,
    pub parent_count: usize,
    pub parents: Vec<u64>,
}
