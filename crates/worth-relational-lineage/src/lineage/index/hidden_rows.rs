//! Each index row as a historical fork sees it: without the ancestor commits
//! recorded after its fork point.

use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::lineage::data::name_resolution::PersistentNameKey;
use crate::lineage::tiered::{
    commitless_rows, CommitKeyedRow, HiddenCommits, NamingReadScope, RowView,
};

use super::member_groups::MemberTenures;
use super::{HolderEpochs, LineageHolder, NameEntry, PersistentNameBranchIndex};

// A lineage's name and holder rows carry no commit of their own: the name's
// entry and the holder's epochs record when each lineage bound.
commitless_rows!(PersistentNameKey, LineageHolder);

impl CommitKeyedRow for NameEntry {
    fn view(&self, hidden: &HiddenCommits) -> RowView<Self> {
        if hidden.hides(self.born) {
            return RowView::Absent;
        }
        let states = hidden.hidden_in(&self.timeline);
        let edges = hidden.hidden_in(&self.forward_edges);
        let events = hidden.hidden_in(&self.group_events);
        if states.is_empty() && edges.is_empty() && events.is_empty() {
            return RowView::Whole;
        }
        let mut shown = self.duplicate_for_branch_fork();
        for commit in &states {
            shown.timeline.remove(commit);
        }
        for commit in &edges {
            shown.forward_edges.remove(commit);
        }
        for commit in &events {
            shown.group_events.remove(commit);
        }
        for lineage in self.lineages_bound_at_hidden(hidden) {
            shown.lineage_commits.remove(&lineage);
        }
        if shown.timeline.is_empty() {
            return RowView::Absent;
        }
        RowView::Part(shown)
    }
}

impl NameEntry {
    pub(super) fn lineages_bound_at_hidden<'a>(
        &'a self,
        hidden: &'a HiddenCommits,
    ) -> impl Iterator<Item = LineageId> + 'a {
        self.lineage_commits
            .iter()
            .filter(|(_, bound_at)| hidden.hides(**bound_at))
            .map(|(lineage, _)| *lineage)
    }
}

impl HolderEpochs {
    pub(super) fn lineages_bound_at_hidden<'a>(
        &'a self,
        hidden: &'a HiddenCommits,
    ) -> impl Iterator<Item = LineageId> + 'a {
        self.0
            .keys()
            .filter(|(bound_at, _)| hidden.hides(*bound_at))
            .map(|(_, lineage)| *lineage)
    }
}

impl CommitKeyedRow for HolderEpochs {
    fn view(&self, hidden: &HiddenCommits) -> RowView<Self> {
        let touched = self.0.iter().any(|((bound_at, _), ended_at)| {
            hidden.hides(*bound_at) || ended_at.is_some_and(|end| hidden.hides(end))
        });
        if !touched {
            return RowView::Whole;
        }
        let shown: im::OrdMap<(CommitId, LineageId), Option<CommitId>> = self
            .0
            .iter()
            .filter(|((bound_at, _), _)| !hidden.hides(*bound_at))
            .map(|(epoch, ended_at)| (*epoch, ended_at.filter(|end| !hidden.hides(*end))))
            .collect();
        if shown.is_empty() {
            return RowView::Absent;
        }
        RowView::Part(Self(shown))
    }
}

impl CommitKeyedRow for MemberTenures {
    fn view(&self, hidden: &HiddenCommits) -> RowView<Self> {
        let mut shown: Option<Self> = None;
        for (scheme, tenure) in self {
            let commits = hidden.hidden_in(tenure);
            if commits.is_empty() {
                continue;
            }
            let mut kept = tenure.clone();
            for commit in &commits {
                kept.remove(commit);
            }
            let shown = shown.get_or_insert_with(|| self.clone());
            if kept.is_empty() {
                shown.remove(scheme);
            } else {
                shown.insert(scheme.clone(), kept);
            }
        }
        match shown {
            None => RowView::Whole,
            Some(shown) if shown.is_empty() => RowView::Absent,
            Some(shown) => RowView::Part(shown),
        }
    }
}

impl PersistentNameBranchIndex {
    /// The name `lineage` carries, unless it bound at a hidden commit.
    ///
    /// Complexity: O(log N), and one more probe on a historical fork.
    pub(crate) fn name_of_lineage(
        &self,
        lineage: LineageId,
        scope: &NamingReadScope,
    ) -> Option<PersistentNameKey> {
        let key = self.lineage_names.get_in(&lineage, scope).copied()?;
        if self.names.hidden().is_some() {
            let entry = self.names.get_in(&key, scope)?;
            entry.lineage_commits.contains_key(&lineage).then_some(())?;
        }
        Some(key)
    }

    /// The record `lineage` was created for, unless it bound at a hidden commit.
    pub(crate) fn holder_of_lineage(
        &self,
        lineage: LineageId,
        scope: &NamingReadScope,
    ) -> Option<LineageHolder> {
        let holder = self.lineage_holders.get_in(&lineage, scope).copied()?;
        if self.holder_lineages.hidden().is_some() {
            let epochs = self.holder_lineages.get_in(&holder, scope)?;
            epochs.find_latest_key(lineage)?;
        }
        Some(holder)
    }
}
