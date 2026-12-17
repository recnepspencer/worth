//! A transaction's governance of branches: each branch's approval group
//! thresholds, edited one group at a time, and every protected branch with
//! its rules. Each read goes through the tracked home draft, so a change
//! landing after the transaction began refuses it at the fence and the
//! caller decides again on the new rows: two stewards each adding a group
//! both land.

use std::collections::BTreeMap;
use std::num::NonZeroU8;

use worth_authz::BranchProtection;
use worth_id::{BranchId, EntityId};
use worth_value::Value;

use super::tx::Tx;
use crate::constraints::{approval_groups_key, decode_approval_groups, protection_key};
use crate::rows::{cell, BranchSharingRow};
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
    /// them, in group order; the read joins its read set.
    pub fn approval_groups(
        &mut self,
        branch: BranchId,
    ) -> Result<Vec<(EntityId, NonZeroU8)>, Error> {
        self.base.reference(branch)?;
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
    /// protection and group row read joins the read set.
    pub fn protected_branches(&mut self) -> Result<Vec<ProtectedBranch>, Error> {
        let branches: Vec<BranchId> = self.base.branches.keys().copied().collect();
        let mut protected = Vec::new();
        for branch in branches {
            let recorded = match self.home.get(&protection_key(branch))? {
                Some(row) => BranchSharingRow::decode(&row)?.protection(),
                None => self.base.reference(branch)?.sharing.protection(),
            };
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
