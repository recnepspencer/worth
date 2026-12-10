//! A branch's sharing protection, every flag of it and the branch policy it
//! names: the one codec of a protection for its home row, the WAL and the
//! checkpoint alike. Each encoding names every flag, so a flag added here
//! is a compile error in each until it is stored.

use worth_authz::{BranchPolicyId, BranchProtection};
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
    /// The branch policy's id, when the protection names one.
    pub(crate) policy: Option<u32>,
}

/// The bit of [`BranchSharingRow::bits`] saying a policy id follows.
const POLICY_BIT: u64 = 1 << 7;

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
            policy: protection.policy().map(BranchPolicyId::get),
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
            policy,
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
        let flags = set
            .into_iter()
            .filter(|(on, _)| *on)
            .fold(BranchProtection::open(), |protection, (_, set)| {
                set(protection)
            });
        match policy {
            Some(policy) => flags.governed_by(BranchPolicyId::new(policy)),
            None => flags,
        }
    }

    /// The home row: one boolean field per flag, then the policy id, or
    /// `false` when the protection names none.
    pub(crate) fn cell(self) -> Cell {
        let Self {
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
            policy,
        } = self;
        let mut fields: Vec<Value> = [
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
        .collect();
        fields.push(policy.map_or(Value::Bool(false), |id| Value::UInt(u64::from(id))));
        cell(fields)
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::Bool(forbids_direct_writes), Value::Bool(requires_distinct_approver), Value::Bool(forbids_delete), Value::Bool(forbids_merge_as_source), Value::Bool(forbids_merge_into), Value::Bool(forbids_branch_from), Value::Bool(shares_workspace), ref policy] =
            *fields
        else {
            return Err(corrupt());
        };
        let policy = match policy {
            Value::Bool(false) => None,
            Value::UInt(id) => Some(u32::try_from(*id).map_err(|_| corrupt())?),
            Value::Bool(true)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Decimal(_)
            | Value::BigInt(_)
            | Value::Text(_)
            | Value::Bytes(_)
            | Value::Date(_)
            | Value::Timestamp(_)
            | Value::Entity(_)
            | Value::Name(_)
            | Value::Blob(_)
            | Value::Secret(_)
            | Value::Stamp(_) => return Err(corrupt()),
        };
        Ok(Self {
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
            policy,
        })
    }

    /// The WAL and checkpoint form: one bit per flag, in declaration order,
    /// then [`POLICY_BIT`] and the policy id above it when one is named.
    pub(crate) fn bits(self) -> u64 {
        let Self {
            forbids_direct_writes,
            requires_distinct_approver,
            forbids_delete,
            forbids_merge_as_source,
            forbids_merge_into,
            forbids_branch_from,
            shares_workspace,
            policy,
        } = self;
        let flags = [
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
        .fold(0, |bits, (at, on)| bits | u64::from(on) << at);
        match policy {
            Some(id) => flags | POLICY_BIT | u64::from(id) << 8,
            None => flags,
        }
    }

    /// The flags `bits` holds, refusing any bit past the policy id and a
    /// policy id without its bit.
    pub(crate) fn from_bits(bits: u64) -> Option<Self> {
        let flag = |at: u8| bits >> at & 1 == 1;
        let policy = match bits & POLICY_BIT != 0 {
            true => Some(u32::try_from(bits >> 8).ok()?),
            false if bits >> 8 == 0 => None,
            false => return None,
        };
        Some(Self {
            forbids_direct_writes: flag(0),
            requires_distinct_approver: flag(1),
            forbids_delete: flag(2),
            forbids_merge_as_source: flag(3),
            forbids_merge_into: flag(4),
            forbids_branch_from: flag(5),
            shares_workspace: flag(6),
            policy,
        })
    }
}
