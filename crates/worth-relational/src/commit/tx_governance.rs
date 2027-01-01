//! Governance at the transaction's opening root. The fence checks home
//! row ranges, grant index predicates and the branch catalog before a
//! decision can publish. Approval edits also see their own pending writes.

use super::{tx::Tx, DbRoot};
use crate::{
    constraints::{approval_groups_key, decode_approval_groups, grant_at, membership_key},
    rows::{cell, RowKey, NO_ITEM},
    ConflictReason, Error,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU8,
};
use worth_authz::{Authorizer, BranchProtection, FactReader, Grant, GrantTarget};
use worth_id::{BranchId, EntityId, Stamp};
use worth_value::Value;

/// A branch whose enforced protection is not open, as one transaction
/// reads it: its protection and its approval group thresholds.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtectedBranch {
    pub branch: BranchId,
    pub protection: BranchProtection,
    pub approval_groups: Vec<(EntityId, NonZeroU8)>,
}

/// The by-subject grant index spans global lanes and all branch
/// partitions. A point read of each hit would miss new grants, including
/// inherited ones on a new fork. Retain the predicate even for zero hits.
#[derive(Clone, Default)]
pub(super) struct GrantReads {
    subjects: BTreeSet<EntityId>,
    versions: BTreeMap<RowKey, Stamp>,
}

impl GrantReads {
    pub(super) fn hold(&self, now: &DbRoot) -> Result<(), Error> {
        if self.subjects.is_empty() {
            return Ok(());
        }
        let home = &now.home_rows;
        let mut count = 0;
        let mut changed = false;
        now.authority
            .of(home)?
            .visit_grants(home, &self.subjects, |key, row| {
                count += 1;
                changed |= self.versions.get(&key) != Some(&row.stamp());
            })?;
        if changed || count != self.versions.len() {
            return Err(Error::Conflict(ConflictReason::ReadSetChanged));
        }
        Ok(())
    }
}

impl Tx {
    /// A branch action only spends its approval on the heads it judged.
    pub fn record_branch_action(
        &mut self,
        source: BranchId,
        digest: [u8; 32],
        approvers: Vec<EntityId>,
    ) -> Result<(), Error> {
        let head = self.base.reference(source)?.head;
        self.catalog.approved_heads = Some([(self.branch, self.reference.head), (source, head)]);
        self.governed.approvers = approvers;
        self.spend_nonce(
            crate::constraints::action_nonce_key(digest),
            Error::ActionPlanSpent,
        )
    }
    /// Admission has already recorded the joint tally on this transaction.
    pub fn spend_signed_merge(
        &mut self,
        source: BranchId,
        action: worth_authz::SignedAction,
    ) -> Result<(), Error> {
        if !self.is_merging() || self.actor().is_none() {
            return Err(Error::StalePlan(crate::StalePlanReason::EvidenceChanged));
        }
        let counted = std::mem::take(&mut self.governed.approvers);
        self.record_branch_action(source, action.digest, counted)?;
        self.governed.signed = Some(action);
        Ok(())
    }
    /// Installed grants on the target at the opening root, in id order.
    pub fn list_grants(&mut self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        self.with_facts(|facts| {
            let mut grants = Vec::new();
            facts.grants_on(target, &mut grants);
            grants
        })
    }
    /// All transitive groups, excluding the principal even on a cycle.
    pub fn principal_groups(&mut self, principal: EntityId) -> Result<Vec<EntityId>, Error> {
        let mut subjects = self.subjects_of(principal)?;
        subjects.remove(&principal);
        Ok(subjects.into_iter().collect())
    }
    /// Fence every outgoing membership range in the closure, including
    /// its leaves: any new path must start with an edge from this set.
    fn subjects_of(&mut self, principal: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        let closure = self.base.membership.of(&self.base.home_rows)?;
        let mut subjects: BTreeSet<_> = closure.reachable_from(principal).collect();
        subjects.insert(principal);
        for &member in &subjects {
            self.home
                .note_range_read(&membership_key(member, NO_ITEM).items_range())?;
        }
        Ok(subjects)
    }
    /// All installed grants held directly, in (target, id) order.
    pub fn grants_held_by(&mut self, principal: EntityId) -> Result<Vec<Grant>, Error> {
        self.subject_grants(BTreeSet::from([principal]))
    }
    /// All installed grants held directly or by a transitive group.
    pub fn grants_reaching(&mut self, principal: EntityId) -> Result<Vec<Grant>, Error> {
        let subjects = self.subjects_of(principal)?;
        self.subject_grants(subjects)
    }
    fn subject_grants(&mut self, subjects: BTreeSet<EntityId>) -> Result<Vec<Grant>, Error> {
        let home = &self.base.home_rows;
        let mut grants = Vec::new();
        self.base
            .authority
            .of(home)?
            .visit_grants(home, &subjects, |key, row| {
                self.grant_reads.versions.insert(key, row.stamp());
                grants.push(grant_at(key, row.cell()));
            })?;
        self.grant_reads.subjects.extend(subjects);
        let mut grants = grants.into_iter().collect::<Result<Vec<_>, _>>()?;
        grants.sort_by_key(|grant| (grant.target(), grant.id()));
        Ok(grants)
    }
    /// Every other author in the principal's linked component, in id order.
    pub fn linked_principals(&mut self, principal: EntityId) -> Result<Vec<EntityId>, Error> {
        let policy = self.schema.policy().clone();
        let links =
            self.with_facts(|facts| Authorizer::new(facts, &policy).linked_principals(principal))??;
        Ok(links.into_iter().collect())
    }
    /// Whether this live catalog entry is an authorized feature fork.
    pub fn is_feature(&mut self, branch: BranchId) -> Result<bool, Error> {
        let reference = self.catalog.rely_on(&self.base.branches, branch)?;
        Ok(reference.execution == crate::Execution::Feature)
    }

    /// The branch's enforced protection at the opening root.
    pub fn protection(&mut self, branch: BranchId) -> Result<BranchProtection, Error> {
        let sharing = self.catalog.rely_on(&self.base.branches, branch)?.sharing;
        let recorded = self.with_facts(|facts| facts.protection(branch, sharing.protection()))?;
        Ok(self.schema.enforced(recorded))
    }
    /// `branch`'s approval group thresholds as this transaction leaves them, in group order; the
    /// read joins its read set, and the branch must still exist when it publishes.
    pub fn approval_groups(
        &mut self,
        branch: BranchId,
    ) -> Result<Vec<(EntityId, NonZeroU8)>, Error> {
        self.catalog.rely_on(&self.base.branches, branch)?;
        match self.home.get(&approval_groups_key(branch))? {
            Some(row) => decode_approval_groups(&row),
            None => Ok(Vec::new()),
        }
    }
    /// Sets `group`'s threshold on `branch`, or removes it on `None`,
    /// keeping every other group's. The row is read before it is written,
    /// so a racing edit of the same branch reruns this one on its result.
    /// A branch left with no group has no row, and its group quorum fails.
    pub fn set_approval_group(
        &mut self,
        branch: BranchId,
        group: EntityId,
        threshold: Option<NonZeroU8>,
    ) -> Result<(), Error> {
        let mut groups: BTreeMap<_, _> = self.approval_groups(branch)?.into_iter().collect();
        match threshold {
            Some(threshold) => groups.insert(group, threshold),
            None => groups.remove(&group),
        };
        let key = approval_groups_key(branch);
        if groups.is_empty() {
            return self.home.delete(key);
        }
        let fields = groups
            .into_iter()
            .flat_map(|(group, count)| [Value::Entity(group), Value::UInt(u64::from(count.get()))]);
        self.home.put(key, cell(fields.collect()))
    }
    /// Every branch of the root this transaction began on whose enforced protection is not open,
    /// in branch order, whether or not anyone may enter it: governance answers for each, and a
    /// front door serving a steward decides the steward's right in the same transaction. Every
    /// protection and group row read joins the read set, and the list of branches is checked
    /// again at the fence: a branch forked or deleted meanwhile reruns the transaction.
    pub fn protected_branches(&mut self) -> Result<Vec<ProtectedBranch>, Error> {
        let mut protected = Vec::new();
        for branch in self.catalog.list(&self.base.branches) {
            let protection = self.protection(branch)?;
            if protection != BranchProtection::open() {
                let approval_groups = self.approval_groups(branch)?;
                protected.push(ProtectedBranch {
                    branch,
                    protection,
                    approval_groups,
                });
            }
        }
        Ok(protected)
    }
}
