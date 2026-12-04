//! One installed scheme's groups: four tables that keep, beside their current
//! rows, the values each commit replaced.

use std::sync::Arc;

use worth_foundational::facade::AggregateIdentity;

use crate::contracts::aggregate_identity::transition::group::model::AggregateContinuityRule;
use crate::contracts::aggregate_identity::transition::group::model::CanonicalGroupMemberIdentity;
use crate::contracts::aggregate_identity::transition::group::state_view::AggregateGroupHeader;
use crate::contracts::graph_member::NativeMemberKey;
use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::tables;
use crate::lineage::tiered::{ColdNamingSource, HiddenCommits, NamingBaseLink};

use super::group_rows::{GroupMemberKey, GroupOwnerRow};
use super::group_table::GroupTable;
use super::group_table_capture::EncodedRow;

pub(crate) type SchemeKey<T> = (String, T);

crate::lineage::clone_fences::assert_not_clone!(SchemeGroups);

/// Group tables owned by one installed scheme. Forks share their deltas.
#[derive(Debug, Eq, PartialEq)]
pub struct SchemeGroups {
    pub(super) id: String,
    pub(super) rule: AggregateContinuityRule,
    /// The scheme's first commit; `None` on a fork from before it, whose cold
    /// route still reaches the scheme's rows, every one hidden.
    pub(super) born: Option<CommitId>,
    pub(super) live: GroupTable<AggregateIdentity, AggregateGroupHeader>,
    pub(super) members: GroupTable<GroupMemberKey, NativeMemberKey>,
    pub(super) retired: GroupTable<AggregateIdentity, ()>,
    pub(super) member_owner: GroupTable<CanonicalGroupMemberIdentity, GroupOwnerRow>,
}

/// Runs `$step` over both sides of every table of a scheme.
macro_rules! each_table {
    ($step:ident) => {
        $step!(live.current);
        $step!(live.replaced);
        $step!(members.current);
        $step!(members.replaced);
        $step!(retired.current);
        $step!(retired.replaced);
        $step!(member_owner.current);
        $step!(member_owner.replaced);
    };
}
pub(super) use each_table;

impl SchemeGroups {
    pub(crate) fn over(
        id: String,
        rule: AggregateContinuityRule,
        born: Option<CommitId>,
        base: Option<NamingBaseLink>,
    ) -> Self {
        Self {
            id,
            rule,
            born,
            live: GroupTable::over(tables::GROUP_LIVE, base.clone()),
            members: GroupTable::over(tables::GROUP_MEMBERS, base.clone()),
            retired: GroupTable::over(tables::GROUP_RETIRED, base.clone()),
            member_owner: GroupTable::over(tables::GROUP_MEMBER_OWNER, base),
        }
    }

    pub(super) fn fork(&self, base: Option<NamingBaseLink>) -> Self {
        Self {
            id: self.id.clone(),
            rule: self.rule,
            born: self.born,
            live: self.live.fork(base.clone()),
            members: self.members.fork(base.clone()),
            retired: self.retired.fork(base.clone()),
            member_owner: self.member_owner.fork(base),
        }
    }

    pub(super) fn hide_commits(&mut self, commits: &Arc<HiddenCommits>, paged: Option<CommitId>) {
        self.live.hide_commits(Arc::clone(commits), paged);
        self.members.hide_commits(Arc::clone(commits), paged);
        self.retired.hide_commits(Arc::clone(commits), paged);
        self.member_owner.hide_commits(Arc::clone(commits), paged);
    }

    pub(super) fn settle(
        &mut self,
        store: Option<&ColdNamingStore>,
        resident: bool,
    ) -> Result<(), Cause> {
        let id = &self.id;
        self.live.settle(id, store, resident)?;
        self.members.settle(id, store, resident)?;
        self.retired.settle(id, store, resident)?;
        self.member_owner.settle(id, store, resident)
    }

    pub(super) fn reclaim_unselected(&mut self, commits: &[CommitId]) -> Result<(), Cause> {
        let id = &self.id;
        self.live.reclaim_unselected(id, commits)?;
        self.members.reclaim_unselected(id, commits)?;
        self.retired.reclaim_unselected(id, commits)?;
        self.member_owner.reclaim_unselected(id, commits)
    }

    pub const fn rule(&self) -> AggregateContinuityRule {
        self.rule
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn key<T>(&self, value: T) -> SchemeKey<T> {
        (self.id.clone(), value)
    }

    pub(super) fn rebind_clean(&mut self, base: NamingBaseLink) {
        macro_rules! step {
            ($table:ident . $side:ident) => {
                self.$table.$side.rebind_clean(base.clone());
            };
        }
        each_table!(step);
    }

    pub(super) fn adopt_settlement(&mut self, mask: &HiddenCommits, paged: Option<CommitId>) {
        self.live.adopt_settlement(mask, paged);
        self.members.adopt_settlement(mask, paged);
        self.retired.adopt_settlement(mask, paged);
        self.member_owner.adopt_settlement(mask, paged);
    }

    pub(super) fn rebind_source(
        &mut self,
        source: &Arc<dyn ColdNamingSource>,
        root: Option<&BranchId>,
    ) {
        macro_rules! step {
            ($table:ident . $side:ident) => {
                self.$table.$side.rebind_source(source, root);
            };
        }
        each_table!(step);
    }

    pub(crate) fn base(&self) -> Option<&NamingBaseLink> {
        self.live.current.base()
    }

    pub(crate) fn encoded_changes(&self) -> Vec<EncodedRow> {
        let mut changes = Vec::new();
        macro_rules! step {
            ($table:ident . $side:ident) => {
                changes.extend(self.$table.$side.encoded_changes());
            };
        }
        each_table!(step);
        changes
    }

    pub(crate) fn collect_encoded_in(
        &self,
        store: Option<&ColdNamingStore>,
    ) -> Result<Vec<EncodedRow>, Cause> {
        let mut rows = self.live.collect_encoded_in(&self.id, store)?;
        rows.extend(self.members.collect_encoded_in(&self.id, store)?);
        rows.extend(self.retired.collect_encoded_in(&self.id, store)?);
        rows.extend(self.member_owner.collect_encoded_in(&self.id, store)?);
        Ok(rows)
    }
}
