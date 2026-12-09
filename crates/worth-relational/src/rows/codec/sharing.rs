//! A branch's sharing protection, every flag of it: the one codec of a
//! protection for its home row, the WAL and the checkpoint alike. Each
//! encoding names every flag, so a flag added here is a compile error in
//! each until it is stored.

use worth_authz::BranchProtection;
use worth_value::Value;

use super::super::cell::{cell, Cell};
use crate::Error;

/// A branch protection row, one named flag per protection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BranchSharingRow {
    pub(crate) forbids_direct_writes: bool,
    pub(crate) requires_distinct_approver: bool,
    pub(crate) forbids_delete: bool,
    pub(crate) forbids_merge_as_source: bool,
    pub(crate) forbids_merge_into: bool,
    pub(crate) forbids_branch_from: bool,
    pub(crate) shares_workspace: bool,
}

fn corrupt() -> Error {
    Error::Corrupt("branch protection row")
}

impl BranchSharingRow {
    pub(crate) fn of(protection: BranchProtection) -> Self {
        Self {
            forbids_direct_writes: protection.forbids_direct_writes(),
            requires_distinct_approver: protection.requires_distinct_approver(),
            forbids_delete: protection.forbids_delete(),
            forbids_merge_as_source: protection.forbids_merge_as_source(),
            forbids_merge_into: protection.forbids_merge_into(),
            forbids_branch_from: protection.forbids_branch_from(),
            shares_workspace: protection.shares_workspace(),
        }
    }

    pub(crate) fn protection(self) -> BranchProtection {
        let Self {
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
        } = self;
        let set: [(bool, fn(BranchProtection) -> BranchProtection); 7] = [
            (
                forbids_direct_writes,
                BranchProtection::forbid_direct_writes,
            ),
            (
                requires_distinct_approver,
                BranchProtection::require_distinct_approver,
            ),
            (forbids_delete, BranchProtection::forbid_delete),
            (
                forbids_merge_as_source,
                BranchProtection::forbid_merge_as_source,
            ),
            (forbids_merge_into, BranchProtection::forbid_merge_into),
            (forbids_branch_from, BranchProtection::forbid_branch_from),
            (shares_workspace, BranchProtection::share_workspace),
        ];
        set.into_iter()
            .filter(|(on, _)| *on)
            .fold(BranchProtection::open(), |protection, (_, set)| {
                set(protection)
            })
    }

    /// The home row: one boolean field per flag.
    pub(crate) fn cell(self) -> Cell {
        let Self {
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
        } = self;
        cell(
            [
                forbids_direct_writes,
                requires_distinct_approver,
                forbids_delete,
                forbids_merge_as_source,
                forbids_merge_into,
                forbids_branch_from,
                shares_workspace,
            ]
            .into_iter()
            .map(Value::Bool)
            .collect(),
        )
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::Bool(forbids_direct_writes), Value::Bool(requires_distinct_approver), Value::Bool(forbids_delete), Value::Bool(forbids_merge_as_source), Value::Bool(forbids_merge_into), Value::Bool(forbids_branch_from), Value::Bool(shares_workspace)] =
            *fields
        else {
            return Err(corrupt());
        };
        Ok(Self {
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
        })
    }

    /// The WAL and checkpoint form: one bit per flag, in declaration order.
    pub(crate) fn bits(self) -> u8 {
        let Self {
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
        } = self;
        [
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
        ]
        .into_iter()
        .enumerate()
        .fold(0, |bits, (at, on)| bits | u8::from(on) << at)
    }

    /// The flags `bits` holds, refusing any bit past the last flag.
    pub(crate) fn from_bits(bits: u8) -> Option<Self> {
        let flag = |at: u8| bits >> at & 1 == 1;
        (bits >> 7 == 0).then(|| Self {
            forbids_direct_writes: flag(0),
            requires_distinct_approver: flag(1),
            forbids_delete: flag(2),
            forbids_merge_as_source: flag(3),
            forbids_merge_into: flag(4),
            forbids_branch_from: flag(5),
            shares_workspace: flag(6),
        })
    }
}
