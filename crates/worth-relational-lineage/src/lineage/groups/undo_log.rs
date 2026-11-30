//! The group rows each commit replaced, so a fork or a read behind the head
//! takes those rows back instead of replaying group lineage.
//!
//! The log covers the commits since the branch's cold base last moved. An older
//! commit's state is replayed from the checkpoint's group log.

use std::collections::BTreeMap;

use worth_foundational::facade::AggregateIdentity;

use crate::contracts::aggregate_identity::transition::group::model::CanonicalGroupMemberIdentity;
use crate::contracts::aggregate_identity::transition::group::state_view::AggregateGroupHeader;
use crate::contracts::graph_member::NativeMemberKey;
use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::tiered::{CowMap, HiddenCommits, NamingBaseLink, Overwritten};

use super::branch_state::{BranchGroupState, SchemeGroups, SchemeKey};
use super::group_rows::{GroupMemberKey, GroupOwnerRow};
use super::CommittedGroupTransition;

/// The rows one commit replaced in one scheme.
#[derive(Debug)]
pub(super) struct SchemeUndo {
    scheme_id: String,
    /// The commit was the scheme's first.
    began: bool,
    live: Vec<Overwritten<SchemeKey<AggregateIdentity>, AggregateGroupHeader>>,
    members: Vec<Overwritten<SchemeKey<GroupMemberKey>, NativeMemberKey>>,
    retired: Vec<Overwritten<SchemeKey<AggregateIdentity>, ()>>,
    member_owner: Vec<Overwritten<SchemeKey<CanonicalGroupMemberIdentity>, GroupOwnerRow>>,
}

/// The rows each commit replaced, by commit.
///
/// Complexity: clone is `O(1)`.
#[derive(Debug, Clone, Default)]
pub(super) struct GroupUndoLog {
    by_commit: CowMap<CommitId, Vec<SchemeUndo>>,
    /// The commit the log starts after; `None` starts at the empty state.
    after: Option<CommitId>,
    /// Ancestor commits a historical fork does not hold.
    hidden: HiddenCommits,
}

impl GroupUndoLog {
    pub(super) fn starting_after(after: Option<CommitId>) -> Self {
        Self {
            after,
            ..Self::default()
        }
    }

    pub(super) fn record(&mut self, commit: CommitId, schemes: Vec<SchemeUndo>) {
        self.by_commit.insert(commit, schemes);
    }

    /// Whether every commit after `commit` can be taken back.
    fn reaches(&self, commit: CommitId) -> bool {
        self.after.is_none_or(|after| after <= commit)
    }

    /// The newest commit at or before `commit` that this branch holds.
    fn newest_at(&self, mut commit: CommitId) -> Option<CommitId> {
        loop {
            let Some((at, _)) = self.by_commit.at_or_below(&commit) else {
                return self.after;
            };
            match self.hidden.hidden_after(*at) {
                Some(after) => commit = after,
                None => return Some(*at),
            }
        }
    }

    /// The rows of this branch's commits after `commit`, newest first.
    fn newest_first_after(&self, commit: CommitId) -> Vec<&SchemeUndo> {
        let next = CommitId(commit.0.saturating_add(1));
        let mut schemes: Vec<_> = self
            .by_commit
            .iter_from(&next)
            .filter(|(at, _)| !self.hidden.hides(**at))
            .flat_map(|(_, schemes)| schemes.iter())
            .collect();
        schemes.reverse();
        schemes
    }
}

impl SchemeGroups {
    /// Installs one verified transition, returning the rows it replaced.
    pub(super) fn install_recording(
        &mut self,
        committed: &CommittedGroupTransition,
        began: bool,
    ) -> Result<SchemeUndo, Cause> {
        self.live.record_overwritten();
        self.members.record_overwritten();
        self.retired.record_overwritten();
        self.member_owner.record_overwritten();
        let installed = self.install(committed);
        let undo = SchemeUndo {
            scheme_id: self.id().to_owned(),
            began,
            live: self.live.take_overwritten(),
            members: self.members.take_overwritten(),
            retired: self.retired.take_overwritten(),
            member_owner: self.member_owner.take_overwritten(),
        };
        installed.map(|()| undo)
    }

    /// Writes every put-back row into its table, for a capture to diff.
    pub(super) fn settle_restored(&mut self) {
        self.live.settle_restored();
        self.members.settle_restored();
        self.retired.settle_restored();
        self.member_owner.settle_restored();
    }

    /// Reads the same cold rows, if any, through another branch's `base`.
    fn move_base(&mut self, base: Option<&NamingBaseLink>) {
        self.live.move_base(base);
        self.members.move_base(base);
        self.retired.move_base(base);
        self.member_owner.move_base(base);
    }

    fn take_back(&mut self, newest_first: &[&SchemeUndo]) -> Result<(), Cause> {
        self.live
            .put_back(newest_first.iter().flat_map(|undo| undo.live.iter().rev()))?;
        self.members.put_back(
            newest_first
                .iter()
                .flat_map(|undo| undo.members.iter().rev()),
        )?;
        self.retired.put_back(
            newest_first
                .iter()
                .flat_map(|undo| undo.retired.iter().rev()),
        )?;
        self.member_owner.put_back(
            newest_first
                .iter()
                .flat_map(|undo| undo.member_owner.iter().rev()),
        )
    }
}

impl BranchGroupState {
    /// Starts the log over at the current state, once the rows it would put
    /// back no longer sit over the base they were replaced on.
    pub(crate) fn restart_undo_log(&mut self) {
        self.undo = GroupUndoLog::starting_after(self.latest_commit);
    }

    /// Drops the rows no state at or above `floor` takes back.
    pub(crate) fn forget_undo_before(&mut self, floor: CommitId) {
        while let Some(first) = self.undo.by_commit.first().map(|(at, _)| *at)
            && first <= floor
        {
            self.undo.by_commit.remove(&first);
            if !self.undo.hidden.hides(first) {
                self.undo.after = Some(first);
            }
        }
    }

    /// This state with every put-back row in its table, for a capture to diff.
    pub(crate) fn settled(&self) -> Self {
        let mut settled = self.fork(self.base.clone());
        for groups in settled.schemes.values_mut() {
            groups.settle_restored();
        }
        settled
    }

    pub(super) fn reads_cold_base(&self) -> bool {
        self.base.is_some() || self.schemes.values().any(|groups| groups.base().is_some())
    }

    /// This branch's state as of `commit`, forked over `base`; `None` when only
    /// replaying group lineage can tell.
    ///
    /// Complexity: O(schemes + rows changed after `commit` * log live rows),
    /// independent of live groups, names and branches.
    pub(crate) fn fork_at(
        &self,
        commit: CommitId,
        base: Option<NamingBaseLink>,
    ) -> Result<Option<Self>, Cause> {
        let Some(latest) = self.latest_commit.filter(|latest| *latest > commit) else {
            return Ok(Some(self.fork(base)));
        };
        if !self.undo.reaches(commit) {
            return Ok(None);
        }
        let mut by_scheme: BTreeMap<&str, Vec<&SchemeUndo>> = BTreeMap::new();
        for undo in self.undo.newest_first_after(commit) {
            by_scheme.entry(&undo.scheme_id).or_default().push(undo);
        }
        let mut fork = self.fork(self.base.clone());
        for (id, newest_first) in by_scheme {
            if newest_first.iter().any(|undo| undo.began) {
                fork.schemes.remove(id);
                continue;
            }
            let groups = fork.schemes.get_mut(id).ok_or(Cause::Damaged)?;
            groups.take_back(&newest_first)?;
        }
        fork.undo.hidden.hide(commit, latest);
        fork.latest_commit = fork.undo.newest_at(commit);
        fork.earliest_commit = self.earliest_commit.filter(|earliest| *earliest <= commit);
        for groups in fork.schemes.values_mut() {
            groups.move_base(base.as_ref());
        }
        fork.base = base;
        Ok(Some(fork))
    }
}
