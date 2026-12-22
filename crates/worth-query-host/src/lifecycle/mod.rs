//! The front door's operations and the one table stating how each passes
//! the home's lifecycle: which close fence admits it, whose authority
//! decides it, and what it may disclose. Every admission names its row
//! (`Core::admit`), so the fence an operation passes is the table's, and
//! the host security court drives [`FrontDoorOp::ALL`] exhaustively.

use worth_relational::{Fence, PrincipalPolicy};

/// One family of front-door operations.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FrontDoorOp {
    /// `Home::session`: a counted session holder.
    OpenSession,
    /// `PinnedSnapshot`s at a head or a commit, and every read through one.
    Read,
    /// `Session::changes`.
    Subscribe,
    /// `Session::act` committing anew on every call.
    Act,
    /// `Home::with_program_transition`.
    Transition,
    /// `Session::act` under an idempotency key.
    KeyedRun,
    /// Home rows and keyed records.
    HomeRows,
    /// Principals, grants and branch protection.
    Governance,
    /// `Session::governance`: grants and memberships a principal changes
    /// on its own authority.
    DelegatedGovernance,
    /// Managed compute jobs: each reads through its principal's pinned
    /// view, and its checkpoints are host records only the job writes.
    Compute,
    /// `Session::begin_gesture`.
    Gesture,
    /// Named branches: create, look up, list, delete.
    Branches,
    /// Undo, redo, history lines and bookmarks.
    History,
    /// Blob writers and leases.
    Blobs,
    /// Secret reveals and rotations.
    Secrets,
    /// `Session::commit_info`.
    CommitInfo,
    /// `Session::commit_log`: the disclosed first-parent commit log.
    CommitLog,
    /// `Session::live`: a query re-evaluated as the branch moves, with an
    /// optional fold.
    Live,
    /// `MergeReview` row diffs from `SessionBranches::preview_merge`.
    PreviewMerge,
    /// `Home::effects`: the home effect ledger, for the trusted driver.
    Effects,
    /// `Home::tick_schedules`, `Home::next_wake`, `Home::schedule_posture`
    /// and `Home::set_schedule_posture`.
    Schedules,
    /// `HomeStorage::retire_keyed_runs`.
    RetireKeyedRuns,
    /// `HomeStorage::retire_memos_within_budget`.
    RetireMemos,
    /// `Home::reconciliation_status`, `Home::watch_reconciliation` and
    /// `Home::reconcile_branch`: the fleet against the program's row rules.
    Reconcile,
}

/// What an operation may return to its principal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disclosure {
    /// Rows, fields and commits as the principal's view discloses them: a
    /// hidden row answers exactly as an absent one.
    ViewFiltered,
    /// The home's own state (principals, grants, protection), for the
    /// trusted caller of the home rather than a principal.
    HomeTrusted,
}

/// How one front-door operation passes the lifecycle. Only `fence` is
/// enforced by the table itself: `Core::admit` refuses an operation its
/// fence does not admit. `principal` and `disclosure` state the contract
/// each operation's own code keeps (authorizing through the session's
/// principal, filtering through its view); the host's front-door security
/// court holds every row to them.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrontDoorStageSpec {
    pub fence: Fence,
    pub principal: PrincipalPolicy,
    pub disclosure: Disclosure,
}

const fn spec(
    fence: Fence,
    principal: PrincipalPolicy,
    disclosure: Disclosure,
) -> FrontDoorStageSpec {
    FrontDoorStageSpec {
        fence,
        principal,
        disclosure,
    }
}

impl FrontDoorOp {
    pub const ALL: &'static [Self] = &[
        Self::OpenSession,
        Self::Read,
        Self::Subscribe,
        Self::Act,
        Self::Transition,
        Self::KeyedRun,
        Self::HomeRows,
        Self::Governance,
        Self::DelegatedGovernance,
        Self::Compute,
        Self::Gesture,
        Self::Branches,
        Self::History,
        Self::Blobs,
        Self::Secrets,
        Self::CommitInfo,
        Self::CommitLog,
        Self::Live,
        Self::PreviewMerge,
        Self::Effects,
        Self::Schedules,
        Self::RetireKeyedRuns,
        Self::RetireMemos,
        Self::Reconcile,
    ];

    /// The lifecycle row of this operation.
    #[rustfmt::skip]
    pub const fn spec(self) -> FrontDoorStageSpec {
        use Disclosure::{HomeTrusted as Trusted, ViewFiltered as Filtered};
        use PrincipalPolicy::{ActorIfPresent as Actor, BranchCapability as Capability};
        match self {
            Self::OpenSession => spec(Fence::SessionThenPublication, PrincipalPolicy::Trusted, Filtered),
            Self::Read | Self::Subscribe | Self::CommitInfo | Self::Compute | Self::Blobs
            | Self::CommitLog | Self::Live => spec(Fence::HolderEntry, Actor, Filtered),
            Self::PreviewMerge => spec(Fence::Publication, Capability, Filtered),
            Self::Effects | Self::Schedules | Self::RetireKeyedRuns | Self::RetireMemos | Self::Reconcile => spec(Fence::Publication, PrincipalPolicy::Trusted, Trusted),
            Self::Act | Self::KeyedRun | Self::HomeRows | Self::History | Self::DelegatedGovernance => spec(Fence::Publication, Actor, Filtered),
            Self::Transition | Self::Branches | Self::Gesture => spec(Fence::Publication, Capability, Filtered),
            Self::Governance => spec(Fence::Publication, PrincipalPolicy::Trusted, Trusted),
            Self::Secrets => spec(Fence::EntryThenPublication, Actor, Filtered),
        }
    }

    /// Whether the fence admits this operation once the home began closing.
    pub const fn admitted_while_closing(self) -> bool {
        match self.spec().fence {
            Fence::Drain | Fence::WriterOnly | Fence::CloseItself => true,
            Fence::SessionThenPublication
            | Fence::Publication
            | Fence::EntryThenPublication
            | Fence::HolderEntry => false,
        }
    }
}
