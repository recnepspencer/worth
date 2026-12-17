//! A transaction's governance of branches: each branch's approval group
//! thresholds, edited one group at a time, and every protected branch with
//! its rules. Each read goes through the tracked home draft, and each
//! branch it relies on, or the whole catalog it lists, is checked again at
//! the fence, so a change landing after the transaction began refuses it
//! there and the caller decides again on what that change left: two
//! stewards each adding a group both land, and a group added to a branch
//! deleted meanwhile is refused, not left behind.

use std::collections::BTreeMap;
use std::num::NonZeroU8;

use worth_authz::BranchProtection;
use worth_id::{BranchId, EntityId};
use worth_value::Value;

use super::tx::Tx;
use crate::constraints::{approval_groups_key, decode_approval_groups};
use crate::rows::cell;
use crate::Error;

/// A branch whose enforced protection is not open, as one transaction
/// reads it: its protection and its approval group thresholds.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtectedBranch {
    pub branch: BranchId,
    pub protection: BranchProtection,
    pub approval_groups: Vec<(EntityId, NonZeroU8)>,
}

impl Tx {
    /// `branch`'s approval group thresholds as this transaction leaves
    /// them, in group order; the read joins its read set, and the branch
    /// must still exist when it publishes.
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

    /// Every branch of the root this transaction began on whose enforced
    /// protection is not open, in branch order, whether or not anyone may
    /// enter it: governance answers for each, and a front door serving a
    /// steward decides the steward's right in the same transaction. Every
    /// protection and group row read joins the read set, and the list of
    /// branches is checked again at the fence: a branch forked or deleted
    /// meanwhile reruns the transaction.
    pub fn protected_branches(&mut self) -> Result<Vec<ProtectedBranch>, Error> {
        let mut protected = Vec::new();
        for branch in self.catalog.list(&self.base.branches) {
            let sharing = self.base.reference(branch)?.sharing;
            let recorded = self.with_facts(|f| f.protection(branch, sharing.protection()))?;
            let protection = self.schema.enforced(recorded);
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
