//! The transition registry: every way the spine changes a branch's rows
//! or moves its head, and the one table deciding which spine law each
//! obeys. [`Transition::laws`] is the only source of those decisions: the
//! stage checks, the identified-edge settling, the whole-branch reconcile
//! and the manual-field merge each read their column here, so a new
//! transition does not compile until every column is decided for it, and a
//! new column until every transition decides it. The table names every
//! row and every field, with no catch-all arm and no struct update.
//!
//! Which branches an operation takes away and which protection flag may
//! refuse it are the `Publication` and `ProtectionCheck` columns of the
//! lifecycle tables. Opening, forking an environment and closing write no
//! branch rows: they are rows of [`HomeOperation`](super::HomeOperation).
//!
//! | transition | reconcile | invariants | isolation | co-disclosure | edges | manual fields |
//! |---|---|---|---|---|---|---|
//! | `Commit` | keeps stamp | enforce | enforce | enforce | follow | not merged |
//! | `FastForward` | source unreconciled | enforce | enforce | enforce | exempt | not merged |
//! | `ThreeWayMerge` | source unreconciled | enforce | enforce | enforce | follow | escalate |
//! | `CherryPick`, `Revert`, `ReapplyMerge`, `AdoptGesture` | keeps stamp | enforce | enforce | enforce | follow | as any field |
//! | `ProgramMigration`, `Reconcile` | always | enforce | enforce | enforce | follow | not merged |
//! | `Undo`, `Redo` | exempt | exempt | exempt | exempt | exempt | not merged |

use super::commit_table::CommitLifecycle;
use crate::git::ManualMerge;
use crate::rows::RowKey;
use std::collections::BTreeSet;
use EdgeLaw as G;
use Enforcement::{Enforce, Exempt};
use ManualLaw as M;
use ReconcileLaw as R;

/// One way the spine changes a branch's rows or moves its head.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Transition {
    /// An action's own commit: `Home::act`, `Home::commit`, a keyed run, a
    /// schedule firing.
    Commit,
    /// A merge whose target is behind its source: the ref moves to the
    /// source head.
    FastForward,
    /// A merge commit of a source into a target. Its preview, which
    /// publishes nothing, merges and judges as it would (manual fields,
    /// identified edges, the stage laws) but never reconciles.
    ThreeWayMerge,
    CherryPick,
    Revert,
    /// A merge that was undone or reverted, applied again.
    ReapplyMerge,
    /// A gesture's net change committed onto the branch it was opened over.
    AdoptGesture,
    /// The ref moves back to its undo group's parent. A rewind begins no
    /// transaction (its operation is no `CommitOp`): it writes no rows.
    Undo,
    /// The ref moves forward along its redo tip.
    Redo,
    /// `Home::with_program_transition`: a branch migrated to the program's
    /// next version.
    ProgramMigration,
    /// A branch stamped with the program's rule set.
    Reconcile,
}

/// When a transition checks every law over the whole branch it lands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReconcileLaw {
    /// Always, and it stamps the program's rule set.
    Always,
    /// When the rows it lands carry an older rule set than the program's,
    /// and then it stamps the program's.
    WhenSourceUnreconciled,
    /// Never: it checks the rows it writes, and the branch keeps its stamp
    /// while that stamp covers the program's rule set.
    KeepsBranchStamp,
    /// Never: it writes no rows, and each head it lands carries the stamp
    /// its own commit recorded.
    Exempt,
}

impl ReconcileLaw {
    pub(crate) fn required(self, covered: bool) -> bool {
        match self {
            Self::Always => true,
            Self::WhenSourceUnreconciled => !covered,
            Self::KeepsBranchStamp | Self::Exempt => false,
        }
    }
}

/// Whether a transition checks a law over the rows it writes (and over
/// the whole branch when it reconciles), or writes no rows and lands only
/// heads whose own commits checked it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Enforcement {
    Enforce,
    Exempt,
}

impl Enforcement {
    pub(crate) const fn enforced(self) -> bool {
        match self {
            Self::Enforce => true,
            Self::Exempt => false,
        }
    }
}

/// Whether a transition settles identified edges from the rows holding
/// them before its laws read the graph.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EdgeLaw {
    Follow,
    /// It writes no rows: each head it lands settled its own edges.
    Exempt,
}

/// How a transition's three-way merge treats manual fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ManualLaw {
    /// Every source change of a manual field escalates: a branch merge.
    Escalate,
    /// A manual field merges as any other field: a replay is its actor's
    /// own direct write, an adoption the branch's own change.
    MergeAsAnyField,
    /// It runs no three-way merge.
    NotMerged,
}

/// Every spine law decision of one transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TransitionLaws {
    pub(crate) reconcile: ReconcileLaw,
    /// Graph laws, row rules, reachability and scoped invariants.
    pub(crate) invariants: Enforcement,
    pub(crate) partition_isolation: Enforcement,
    /// Co-disclosed placement, and no home grant naming a co-disclosed row.
    pub(crate) co_disclosure: Enforcement,
    pub(crate) identified_edges: EdgeLaw,
    pub(crate) manual_fields: ManualLaw,
}

impl Transition {
    /// Manual fields follow the same transition in publication and history.
    pub(crate) fn manual_merge(self, blind: &BTreeSet<RowKey>) -> ManualMerge<'_> {
        match self.laws().manual_fields {
            ManualLaw::Escalate => ManualMerge::Escalate { blind },
            ManualLaw::MergeAsAnyField | ManualLaw::NotMerged => ManualMerge::Off,
        }
    }

    /// The spine laws this transition obeys.
    pub(crate) const fn laws(self) -> TransitionLaws {
        match self {
            Self::Commit => TransitionLaws {
                reconcile: R::KeepsBranchStamp,
                invariants: Enforce,
                partition_isolation: Enforce,
                co_disclosure: Enforce,
                identified_edges: G::Follow,
                manual_fields: M::NotMerged,
            },
            // The fenced check reads the source head's own rows; an
            // unfenced source carries the rule set its own seals checked,
            // and the head it lands settled its own edges.
            Self::FastForward => TransitionLaws {
                reconcile: R::WhenSourceUnreconciled,
                invariants: Enforce,
                partition_isolation: Enforce,
                co_disclosure: Enforce,
                identified_edges: G::Exempt,
                manual_fields: M::NotMerged,
            },
            Self::ThreeWayMerge => TransitionLaws {
                reconcile: R::WhenSourceUnreconciled,
                invariants: Enforce,
                partition_isolation: Enforce,
                co_disclosure: Enforce,
                identified_edges: G::Follow,
                manual_fields: M::Escalate,
            },
            Self::CherryPick | Self::Revert | Self::ReapplyMerge | Self::AdoptGesture => {
                TransitionLaws {
                    reconcile: R::KeepsBranchStamp,
                    invariants: Enforce,
                    partition_isolation: Enforce,
                    co_disclosure: Enforce,
                    identified_edges: G::Follow,
                    manual_fields: M::MergeAsAnyField,
                }
            }
            Self::ProgramMigration | Self::Reconcile => TransitionLaws {
                reconcile: R::Always,
                invariants: Enforce,
                partition_isolation: Enforce,
                co_disclosure: Enforce,
                identified_edges: G::Follow,
                manual_fields: M::NotMerged,
            },
            // A rewind lands only heads its branch already held.
            Self::Undo | Self::Redo => TransitionLaws {
                reconcile: R::Exempt,
                invariants: Exempt,
                partition_isolation: Exempt,
                co_disclosure: Exempt,
                identified_edges: G::Exempt,
                manual_fields: M::NotMerged,
            },
        }
    }
}

impl CommitLifecycle {
    /// The transition this operation makes, and a transaction it begins
    /// carries. A merge's fast-forward makes no transaction: its door names
    /// [`Transition::FastForward`] where it moves the ref.
    pub(crate) const fn transition(self) -> Transition {
        match self {
            Self::Act | Self::ActAsPrincipal | Self::KeyedRun | Self::FireSchedule => {
                Transition::Commit
            }
            Self::MergeBranch | Self::PreviewMerge => Transition::ThreeWayMerge,
            Self::CherryPick => Transition::CherryPick,
            Self::RevertCommit => Transition::Revert,
            Self::ReapplyMerge => Transition::ReapplyMerge,
            Self::AdoptGesture => Transition::AdoptGesture,
            Self::Undo => Transition::Undo,
            Self::Redo => Transition::Redo,
            Self::ProgramTransition => Transition::ProgramMigration,
            Self::ReconcileBranch => Transition::Reconcile,
        }
    }
}
