//! The durable undo custody of personal workspaces: labelled steps and the one
//! redo tip a rewound workspace pins.
//!
//! A step is what one undo reverses: the commit it lands on and the commit it
//! returns to. An unrecorded commit is a step of its own, back to its first
//! parent; a modal group records one step over every commit it adopted.
//! Commits are World commit ordinals, unique in the Home, so a step is found
//! by its commit on every branch whose history holds it: adopting a group
//! moves the workspace to the group's branch, whose history holds the steps
//! recorded before it.
//!
//! While a workspace is undone below its forward tip, one Store frontier pin
//! keeps that tip and every commit between it and the head. The pin is taken
//! before the reference first moves off the tip and released once the head is
//! the tip again, or a new commit diverges from the rewound head. Its lease is
//! the catalog's frontier lease, so reopening expires a pin whose record was
//! never written, and validates the one that was.
use super::catalog::HomeBranchCustody;
use super::record::CustodyRecord;
use super::vocabulary::MAXIMUM_TEXT_BYTES;
use super::HomeBranchCustodyDenial as Denial;
use std::collections::BTreeMap;

mod checkpoint;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::PinId;

/// Human-readable text for one undo step: 1..=256 UTF-8 bytes, no control
/// characters.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct HomeUndoStepLabel(String);

impl HomeUndoStepLabel {
    pub fn new(label: impl Into<String>) -> Result<Self, Denial> {
        let label = label.into();
        if label.is_empty()
            || label.len() > MAXIMUM_TEXT_BYTES
            || label.chars().any(char::is_control)
        {
            return Err(Denial::InvalidUndoLabel);
        }
        Ok(Self(label))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One step of a workspace's undo history: undoing `commit` returns the
/// workspace to `base`, a first-parent ancestor of it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeUndoStep {
    pub branch: u64,
    pub commit: u64,
    pub base: u64,
    pub label: Option<HomeUndoStepLabel>,
}

/// The furthest commit a rewound workspace can redo to, and the frontier pin
/// keeping it. A workspace holds at most one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HomeRedoTip {
    pub tip_commit: u64,
    pub frontier_pin: PinId,
}

/// The fold of undo records: steps by commit and the redo tip of each
/// rewound branch.
#[derive(Default)]
pub(super) struct UndoCustody {
    steps: BTreeMap<u64, HomeUndoStep>,
    redo_tips: BTreeMap<u64, HomeRedoTip>,
}

impl UndoCustody {
    pub(super) fn step(&self, commit: u64) -> Option<&HomeUndoStep> {
        self.steps.get(&commit)
    }

    pub(super) fn redo_tip(&self, branch: u64) -> Option<HomeRedoTip> {
        self.redo_tips.get(&branch).copied()
    }

    fn tips(&self) -> impl Iterator<Item = (u64, HomeRedoTip)> + '_ {
        self.redo_tips.iter().map(|(&branch, &tip)| (branch, tip))
    }

    pub(super) fn pins(&self) -> impl Iterator<Item = PinId> + '_ {
        self.redo_tips.values().map(|tip| tip.frontier_pin)
    }

    /// Refuse an undo record before it is written. A step is recorded once, a
    /// branch pins one tip, and only a pinned tip is released.
    pub(super) fn check(&self, record: &CustodyRecord) -> Result<(), Denial> {
        match record {
            CustodyRecord::UndoStepRecorded(step) => {
                match step.base < step.commit && !self.steps.contains_key(&step.commit) {
                    true => Ok(()),
                    false => Err(Denial::Malformed),
                }
            }
            CustodyRecord::RedoTipPinned { branch, .. } => {
                match self.redo_tips.contains_key(branch) {
                    true => Err(Denial::Malformed),
                    false => Ok(()),
                }
            }
            CustodyRecord::RedoTipReleased { branch } => {
                match self.redo_tips.contains_key(branch) {
                    true => Ok(()),
                    false => Err(Denial::Malformed),
                }
            }
            _ => Ok(()),
        }
    }

    /// Whether an undo record is folded already, exactly as it would fold now.
    pub(super) fn holds(&self, record: &CustodyRecord) -> bool {
        match record {
            CustodyRecord::UndoStepRecorded(step) => self.steps.get(&step.commit) == Some(step),
            CustodyRecord::RedoTipPinned { branch, tip } => self.redo_tips.get(branch) == Some(tip),
            _ => false,
        }
    }

    /// Fold a checked undo record. Answers the pin a release frees.
    pub(super) fn apply(&mut self, record: CustodyRecord) -> Option<PinId> {
        match record {
            CustodyRecord::UndoStepRecorded(step) => {
                self.steps.insert(step.commit, step);
                None
            }
            CustodyRecord::RedoTipPinned { branch, tip } => {
                self.redo_tips.insert(branch, tip);
                None
            }
            CustodyRecord::RedoTipReleased { branch } => {
                self.redo_tips.remove(&branch).map(|tip| tip.frontier_pin)
            }
            _ => unreachable!("only undo records fold here"),
        }
    }
}

impl HomeBranchCustody {
    /// The step undoing `commit`, where one was recorded.
    pub fn undo_step(&self, commit: u64) -> Result<Option<HomeUndoStep>, Denial> {
        self.read(|ledger| Ok(ledger.undo_history().step(commit).cloned()))
    }

    pub fn record_undo_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        step: HomeUndoStep,
    ) -> Result<(), Denial> {
        self.record(request, CustodyRecord::UndoStepRecorded(step))
            .map(drop)
    }

    /// The tip `branch` can redo to, while it is rewound.
    pub fn redo_tip(&self, branch: u64) -> Result<Option<HomeRedoTip>, Denial> {
        self.read(|ledger| Ok(ledger.undo_history().redo_tip(branch)))
    }

    /// Active redo pins to reconcile with World during Home readmission.
    pub fn recorded_redo_tips(&self) -> Result<Vec<(u64, HomeRedoTip)>, Denial> {
        self.read(|ledger| {
            let mut tips: Vec<_> = ledger.undo_history().tips().collect();
            tips.sort_unstable_by_key(|(branch, _)| *branch);
            Ok(tips)
        })
    }

    /// Pin the history through `tip_commit` before `branch` first moves off it.
    /// A branch already rewound keeps its tip: its pin holds every step between.
    pub fn pin_redo_tip(
        &self,
        request: &ExecutionRequest<'_, '_>,
        branch: u64,
        tip_commit: u64,
    ) -> Result<HomeRedoTip, Denial> {
        let existing =
            |ledger: &super::ledger::CustodyLedger| ledger.undo_history().redo_tip(branch);
        self.write_pinned(request, existing, |frontier_pin| {
            let tip = HomeRedoTip {
                tip_commit,
                frontier_pin,
            };
            (CustodyRecord::RedoTipPinned { branch, tip }, tip)
        })
        .map(|(_, tip)| tip)
    }

    /// Release `branch`'s redo tip: the head reached it, diverged from it, or
    /// the branch was shared. A branch without one has nothing to release.
    pub fn release_redo_tip(
        &self,
        request: &ExecutionRequest<'_, '_>,
        branch: u64,
    ) -> Result<(), Denial> {
        if self.redo_tip(branch)?.is_none() {
            return Ok(());
        }
        self.record(request, CustodyRecord::RedoTipReleased { branch })
            .map(drop)
    }
}
