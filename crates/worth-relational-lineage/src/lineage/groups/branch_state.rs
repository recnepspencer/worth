//! One branch's live groups per installed scheme, derived by applying each
//! commit's [`CommittedGroupTransition`]s in publication order.
//!
//! Application is structural verification, never naming: it refuses any
//! transition that retires, keeps or revives a group the branch does not hold
//! in that posture, overlaps two live groups' members, or carries lineage
//! events its own outcome does not imply. Keeper choice and identity minting
//! belong to the group naming authority, which recovery re-runs separately.
//!
//! Each scheme's live group headers, member rows, retired names and member
//! owners are tables that keep the values each commit replaced: a reopened
//! runtime faults, and a commit writes, only the rows the transition touches,
//! and a fork behind the head shares every row.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::contracts::aggregate_identity::transition::group::model::AggregateContinuityRule;
use crate::contracts::history::data::coordinates::CommitId;
use crate::lineage::tiered::{CowMap, HiddenCommits, NamingBaseLink};

use super::denial::GroupStateDenial;
use super::scheme_groups::SchemeGroups;
use super::CommittedGroupTransition;

crate::lineage::clone_fences::assert_not_clone!(BranchGroupState);
crate::lineage::clone_fences::assert_not_clone!(
    crate::contracts::aggregate_identity::transition::group::model::AggregatePriorGroup
);

/// Every installed scheme's groups on one branch.
///
/// Deliberately not `Clone`: head reads borrow the maintained state and forks
/// share tables copy-on-write through [`Self::fork`].
#[derive(Debug, Default)]
pub struct BranchGroupState {
    pub(super) schemes: BTreeMap<String, SchemeGroups>,
    pub(super) earliest_commit: Option<CommitId>,
    pub(super) latest_commit: Option<CommitId>,
    pub(super) base: Option<NamingBaseLink>,
    /// How far back this state reads; derived, so never compared.
    pub(super) history: GroupHistory,
}

/// How far back a branch's group state reads, and which ancestor commits it
/// does not.
#[derive(Debug, Clone, Default)]
pub(super) struct GroupHistory {
    /// The commits applied since `clean_through`, and how many values each
    /// replaced, none of which any other commit did.
    pub(super) applied: CowMap<CommitId, usize>,
    /// The newest commit whose replaced rows the cold base holds.
    pub(super) clean_through: Option<CommitId>,
    /// Ancestor commits a fork behind its source's head does not hold.
    pub(super) hidden: Option<Arc<HiddenCommits>>,
}

impl PartialEq for BranchGroupState {
    fn eq(&self, other: &Self) -> bool {
        self.schemes == other.schemes
            && self.earliest_commit == other.earliest_commit
            && self.latest_commit == other.latest_commit
            && self.base == other.base
    }
}

impl Eq for BranchGroupState {}

impl BranchGroupState {
    /// The state a checkpoint recorded: scheme headers resident, tables cold.
    pub(crate) fn over(
        schemes: impl IntoIterator<Item = (String, AggregateContinuityRule, CommitId)>,
        earliest_commit: Option<CommitId>,
        latest_commit: Option<CommitId>,
        base: Option<NamingBaseLink>,
    ) -> Self {
        Self {
            schemes: schemes
                .into_iter()
                .map(|(id, rule, born)| {
                    let born = Some(born);
                    let groups = SchemeGroups::over(id.clone(), rule, born, base.clone());
                    (id, groups)
                })
                .collect(),
            earliest_commit,
            latest_commit,
            base,
            history: GroupHistory {
                clean_through: latest_commit,
                ..GroupHistory::default()
            },
        }
    }

    pub fn scheme(&self, scheme_id: &str) -> Option<&SchemeGroups> {
        let groups = self.schemes.get(scheme_id)?;
        groups.born.is_some().then_some(groups)
    }

    /// This state for a fork, sharing every table copy-on-write and preserving
    /// whether each individual scheme is backed by `base` or newly resident.
    ///
    /// Complexity: O(schemes).
    pub(crate) fn fork(&self, base: Option<NamingBaseLink>) -> Self {
        Self {
            schemes: self
                .schemes
                .iter()
                .map(|(id, groups)| {
                    let scheme_base = groups.base().and(base.clone());
                    (id.clone(), groups.fork(scheme_base))
                })
                .collect(),
            earliest_commit: self.earliest_commit,
            latest_commit: self.latest_commit,
            base,
            history: self.history.clone(),
        }
    }

    /// Rebinds every scheme table cleanly onto an acknowledged cold base.
    pub(crate) fn rebind_clean(&mut self, base: NamingBaseLink) {
        self.schemes.retain(|_, groups| groups.born.is_some());
        for groups in self.schemes.values_mut() {
            groups.rebind_clean(base.clone());
        }
        self.base = Some(base);
        self.history = GroupHistory {
            clean_through: self.latest_commit,
            ..GroupHistory::default()
        };
    }

    /// Rebinds all existing cold bases onto `source` (and optional `checkpointed_root`).
    pub(crate) fn rebind_source(
        &mut self,
        source: &Arc<dyn crate::lineage::tiered::ColdNamingSource>,
        root: Option<&crate::contracts::history::data::coordinates::BranchId>,
    ) {
        if let Some(base) = &mut self.base {
            *base = base.rebind_source(Arc::clone(source), root);
        }
        for groups in self.schemes.values_mut() {
            groups.rebind_source(source, root);
        }
    }

    /// The actual cold base link backing this branch group state, if any.
    pub(crate) fn base(&self) -> Option<&NamingBaseLink> {
        self.base.as_ref()
    }

    /// The earliest commit whose transitions this state applied.
    pub const fn earliest_commit(&self) -> Option<CommitId> {
        self.earliest_commit
    }

    /// The newest commit whose transitions this state applied.
    pub const fn latest_commit(&self) -> Option<CommitId> {
        self.latest_commit
    }

    /// Installed scheme headers in id order.
    pub(crate) fn scheme_headers(
        &self,
    ) -> impl Iterator<Item = (&str, AggregateContinuityRule, CommitId)> {
        self.schemes
            .values()
            .filter_map(|groups| Some((groups.id(), groups.rule, groups.born?)))
    }

    pub(crate) fn schemes_raw(&self) -> impl Iterator<Item = &SchemeGroups> {
        self.schemes.values()
    }

    /// Verifies one commit's transitions against this state without applying
    /// them.
    ///
    /// Complexity: as [`Self::apply`].
    pub fn verify(&self, transitions: &[CommittedGroupTransition]) -> Result<(), GroupStateDenial> {
        self.verify_funded(transitions, &crate::lineage::tiered::NamingReadScope::new())
    }

    pub(super) fn verify_funded(
        &self,
        transitions: &[CommittedGroupTransition],
        scope: &crate::lineage::tiered::NamingReadScope<'_>,
    ) -> Result<(), GroupStateDenial> {
        let mut seen = BTreeSet::new();
        for committed in transitions {
            let scheme_id = committed.scheme_id();
            scope.admit_fault(1, 512 + scheme_id.len() as u64)?;
            if !seen.insert(scheme_id) {
                return Err(GroupStateDenial::DuplicateScheme {
                    scheme_id: scheme_id.to_owned(),
                });
            }
            let empty;
            let groups = match self.scheme(scheme_id) {
                Some(groups) => groups,
                None => {
                    let rule = committed.scheme.rule();
                    empty = SchemeGroups::over(scheme_id.to_owned(), rule, None, None);
                    &empty
                }
            };
            super::group_verify::verify(groups, committed, scope)?;
        }
        Ok(())
    }

    /// Applies one commit's transitions atomically: every transition is
    /// verified against the state before any of them changes it.
    ///
    /// Complexity: O(T log G) for T touched groups and members and G live
    /// groups and members of the touched schemes.
    pub fn apply(
        &mut self,
        commit: CommitId,
        transitions: &[CommittedGroupTransition],
    ) -> Result<(), GroupStateDenial> {
        self.verify(transitions)?;
        let mut replaced = 0;
        for committed in transitions {
            let (id, rule) = (committed.scheme_id().to_owned(), committed.scheme.rule());
            let begin = || SchemeGroups::over(id.clone(), rule, None, None);
            let groups = self.schemes.entry(id.clone()).or_insert_with(begin);
            if groups.born.is_none() {
                (groups.born, groups.rule) = (Some(commit), rule);
            }
            let before = groups.replaced_len();
            groups.install(commit, committed)?;
            replaced += groups.replaced_len() - before;
        }
        if !transitions.is_empty() {
            self.earliest_commit = Some(self.earliest_commit.map_or(commit, |at| at.min(commit)));
            self.latest_commit = Some(self.latest_commit.map_or(commit, |at| at.max(commit)));
            self.history.applied.insert(commit, replaced);
        }
        Ok(())
    }
}
