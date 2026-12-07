//! A branch's naming under branch-head navigation.
//!
//! A navigated branch's name index and group state show exactly its head
//! commit, so reads, name minting and writes never see an undone commit.
//! Selecting a new head authored on another branch carries that commit's
//! naming. Undo cuts the selected naming at the destination and keeps the
//! state at the redo tip, the branch's *lead*. Redo cuts or reinstalls that
//! lead. These operations share tables without reading their rows.
//!
//! The first commit authored from a navigated head abandons the lead: the
//! undone commits stay hidden, and are recorded as cut so a canonical rebuild
//! skips them too. A checkpoint captures the lead in the branch's place;
//! reopening cuts it at the branch head again
//! ([`LineageNamingBasisBinding::restore_navigated_heads`]).
//!
//! [`LineageNamingBasisBinding::restore_navigated_heads`]: super::LineageNamingBasisBinding::restore_navigated_heads

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::lineage::groups::{BranchGroupState, GroupStateDenial};

use super::branch_tables::BranchTable;
use super::name_indexes::BranchNameIndex;
use super::naming_basis::NamingBasisUnavailable;
use super::LineageState;

type GroupSlot = Result<BranchGroupState, GroupStateDenial>;

/// A navigated branch's naming at its redo tip.
#[derive(Debug)]
pub(super) struct NamingLead {
    /// The head commit the branch's own naming is cut at.
    pub(super) at: CommitId,
    /// The newest commit the lead shows.
    pub(super) tip: CommitId,
    pub(super) index: Option<BranchNameIndex>,
    pub(super) groups: Option<GroupSlot>,
}

impl BranchTable for NamingLead {
    fn separate(&self) -> Self {
        Self {
            at: self.at,
            tip: self.tip,
            index: self.index.as_ref().map(BranchTable::separate),
            groups: self.groups.as_ref().map(BranchTable::separate),
        }
    }
}

impl NamingLead {
    /// This lead cut at `at`: the branch's naming there.
    pub(super) fn cut(
        &self,
        branch: &BranchId,
        at: CommitId,
    ) -> Result<Cut, NamingBasisUnavailable> {
        Cut::at(branch, at, self.index.as_ref(), self.groups.as_ref())
    }

    /// The newest commit the lead's naming records.
    fn newest(&self) -> Option<CommitId> {
        let index = match &self.index {
            Some(BranchNameIndex::Current(index)) => index.head(),
            _ => None,
        };
        let groups = self
            .groups
            .as_ref()
            .and_then(|slot| slot.as_ref().ok())
            .and_then(BranchGroupState::latest_commit);
        index.max(groups)
    }
}

/// The naming components at a selected commit.
#[derive(Debug)]
pub(super) struct Cut {
    pub(super) index: Option<BranchNameIndex>,
    pub(super) groups: Option<GroupSlot>,
}

impl Cut {
    fn at(
        branch: &BranchId,
        commit: CommitId,
        index: Option<&BranchNameIndex>,
        groups: Option<&GroupSlot>,
    ) -> Result<Self, NamingBasisUnavailable> {
        // A navigation replaces an existing branch selection. Preserve the
        // selected tables' cold routes even if the destination has its own
        // root in the same checkpoint.
        let index = match index {
            Some(BranchNameIndex::Current(index)) => Some(BranchNameIndex::Current(
                index
                    .fork_to(branch.clone(), index.base().cloned())
                    .cut_at(commit)
                    .map_err(|denial| NamingBasisUnavailable::from(&denial))?,
            )),
            other => other.map(BranchTable::separate),
        };
        let groups = groups.map(|slot| match slot {
            Ok(groups) => Ok(groups.fork_at(commit, groups.base().cloned())),
            Err(denial) => Err(denial.clone()),
        });
        Ok(Self { index, groups })
    }

    fn unavailable(self) -> Self {
        Self {
            index: self.index.map(|_| {
                BranchNameIndex::Unavailable(
                    crate::lineage::index::PersistentNameIndexDenial::CheckpointedUnavailable,
                )
            }),
            groups: self
                .groups
                .map(|_| Err(GroupStateDenial::CheckpointedUnavailable)),
        }
    }
}

/// The naming a branch-head navigation installs, prepared before the
/// navigation is durable. Only [`LineageState::install_head_navigation`]
/// consumes it.
#[derive(Debug)]
pub struct PreparedNamingNavigation {
    branch: BranchId,
    from: CommitId,
    to: CommitId,
    inherited_from: Option<BranchId>,
    cold_base_moves: u64,
    /// The new selection, or `None` if the current one already applies.
    cut: Option<Cut>,
    /// The lead left in place: `None` once the head is back at the tip.
    lead: Option<NamingLead>,
}

impl LineageState {
    /// Prepares the naming of the selected commit without reading any rows.
    /// A forward selection with no redo lead can carry the authoring branch's
    /// selection. Undo and redo use the branch's own selected history.
    pub(crate) fn prepare_head_navigation(
        &self,
        branch: &BranchId,
        from: CommitId,
        to: CommitId,
        inherited_from: Option<&BranchId>,
    ) -> Result<PreparedNamingNavigation, NamingBasisUnavailable> {
        let mut prepared = PreparedNamingNavigation {
            branch: branch.clone(),
            from,
            to,
            inherited_from: inherited_from.cloned(),
            cold_base_moves: self.cold_base_moves,
            cut: None,
            lead: None,
        };
        let retained = self.navigation_leads.get(branch);
        if retained.is_none() && to > from {
            if let Some(source) = inherited_from {
                prepared.cut = Some(Cut::at(
                    branch,
                    to,
                    self.fork_source_index(source, to),
                    self.fork_source_groups(source, to),
                )?);
            }
            return Ok(prepared);
        }
        let lead = match retained {
            Some(lead) => lead.separate(),
            None => NamingLead {
                at: from,
                tip: from,
                index: self
                    .name_indexes
                    .by_branch
                    .get(branch)
                    .map(BranchTable::separate),
                groups: self
                    .group_states
                    .by_branch
                    .get(branch)
                    .map(BranchTable::separate),
            },
        };
        if lead.at != from || to > lead.tip {
            return Err(NamingBasisUnavailable::Unrecoverable);
        }
        if to == lead.tip {
            prepared.cut = Some(Cut {
                index: lead.index,
                groups: lead.groups,
            });
        } else {
            prepared.cut = Some(lead.cut(branch, to)?);
            prepared.lead = Some(NamingLead { at: to, ..lead });
        }
        Ok(prepared)
    }

    /// Installs a prepared navigation once it is durable. Cannot fail: a cold
    /// base that moved since preparation is cut again from the moved lead.
    pub(crate) fn install_head_navigation(&mut self, prepared: PreparedNamingNavigation) {
        let prepared = if prepared.cold_base_moves == self.cold_base_moves || prepared.cut.is_none()
        {
            prepared
        } else {
            match self.prepare_head_navigation(
                &prepared.branch,
                prepared.from,
                prepared.to,
                prepared.inherited_from.as_ref(),
            ) {
                Ok(again) => again,
                Err(_) => PreparedNamingNavigation {
                    cut: prepared.cut.map(Cut::unavailable),
                    ..prepared
                },
            }
        };
        let Some(cut) = prepared.cut else {
            return;
        };
        let branch = prepared.branch;
        match cut.index {
            Some(index) => self.name_indexes.by_branch.insert(branch.clone(), index),
            None => self.name_indexes.by_branch.remove(&branch),
        }
        match cut.groups {
            Some(groups) => self.group_states.by_branch.insert(branch.clone(), groups),
            None => self.group_states.by_branch.remove(&branch),
        }
        match prepared.lead {
            Some(lead) => self.navigation_leads.insert(branch.clone(), lead),
            None => self.navigation_leads.remove(&branch),
        }
        self.bump_branch_generation(&branch);
    }

    /// A commit authored on `branch` abandons its lead: the undone commits
    /// stay hidden for good.
    ///
    /// Complexity: O(log branches + log cut ranges).
    pub(crate) fn settle_branch_commit(&mut self, branch: &BranchId) {
        let Some(lead) = self.navigation_leads.get(branch) else {
            return;
        };
        let (at, tip) = (lead.at, lead.tip);
        self.navigation_leads.remove(branch);
        let mut cuts = self
            .navigation_cuts
            .get(branch)
            .cloned()
            .unwrap_or_default();
        cuts.hide(at, tip);
        self.navigation_cuts.insert(branch.clone(), cuts);
        self.bump_branch_generation(branch);
    }

    /// Whether a canonical rebuild of a branch reading `branch` through
    /// `bound` skips `commit`: an undone commit `branch` abandoned or holds as
    /// its lead, unless the reader forked at or before that undone run's end.
    pub(super) fn navigation_hides(
        &self,
        branch: &BranchId,
        commit: CommitId,
        bound: CommitId,
    ) -> bool {
        let cut = self
            .navigation_cuts
            .get(branch)
            .and_then(|cuts| cuts.range_of(commit))
            .is_some_and(|(_, through)| bound > through);
        cut || self
            .navigation_leads
            .get(branch)
            .is_some_and(|lead| commit > lead.at && commit <= lead.tip && bound > lead.tip)
    }

    /// Cuts each branch whose reopened naming leads its head `at` (a
    /// checkpoint captured it while undone) back to `at`, keeping the
    /// reopened naming as the branch's lead.
    pub(crate) fn restore_navigated_heads(
        &mut self,
        heads: impl IntoIterator<Item = (BranchId, CommitId)>,
    ) {
        for (branch, at) in heads {
            let lead = NamingLead {
                at,
                tip: at,
                index: self
                    .name_indexes
                    .by_branch
                    .get(&branch)
                    .map(BranchTable::separate),
                groups: self
                    .group_states
                    .by_branch
                    .get(&branch)
                    .map(BranchTable::separate),
            };
            let Some(tip) = lead.newest().filter(|tip| *tip > at) else {
                continue;
            };
            let lead = NamingLead { tip, ..lead };
            let cut = match lead.cut(&branch, at) {
                Ok(cut) => cut,
                Err(_) => Cut {
                    index: lead.index.as_ref().map(|_| {
                        BranchNameIndex::Unavailable(
                            crate::lineage::index::PersistentNameIndexDenial::CheckpointedUnavailable,
                        )
                    }),
                    groups: lead
                        .groups
                        .as_ref()
                        .map(|_| Err(GroupStateDenial::CheckpointedUnavailable)),
                },
            };
            if let Some(index) = cut.index {
                self.name_indexes.by_branch.insert(branch.clone(), index);
            }
            if let Some(groups) = cut.groups {
                self.group_states.by_branch.insert(branch.clone(), groups);
            }
            self.navigation_leads.insert(branch.clone(), lead);
            self.bump_branch_generation(&branch);
        }
    }

    /// Cuts `branch`'s lead at its head again after a checkpoint acknowledged
    /// it as the branch's root. Reads no row.
    pub(super) fn recut_navigated(&mut self, branch: &BranchId) {
        let Some(Ok(cut)) = self
            .navigation_leads
            .get(branch)
            .map(|lead| lead.cut(branch, lead.at))
        else {
            return;
        };
        if let Some(index) = cut.index {
            self.name_indexes.by_branch.insert(branch.clone(), index);
        }
        if let Some(groups) = cut.groups {
            self.group_states.by_branch.insert(branch.clone(), groups);
        }
    }

    /// The lead a checkpoint captures in `branch`'s place, if it is navigated.
    pub(super) fn navigation_lead(&self, branch: &BranchId) -> Option<&NamingLead> {
        self.navigation_leads.get(branch)
    }

    /// The index a fork of `source` at `commit` starts from: its lead when
    /// `commit` is one of the commits `source` was navigated back from.
    pub(super) fn fork_source_index(
        &self,
        source: &BranchId,
        commit: CommitId,
    ) -> Option<&BranchNameIndex> {
        match self.navigation_leads.get(source) {
            Some(lead) if commit > lead.at => lead.index.as_ref(),
            _ => self.name_indexes.by_branch.get(source),
        }
    }

    /// Like [`Self::fork_source_index`], for group state.
    pub(super) fn fork_source_groups(
        &self,
        source: &BranchId,
        commit: CommitId,
    ) -> Option<&GroupSlot> {
        match self.navigation_leads.get(source) {
            Some(lead) if commit > lead.at => lead.groups.as_ref(),
            _ => self.group_states.by_branch.get(source),
        }
    }
}
