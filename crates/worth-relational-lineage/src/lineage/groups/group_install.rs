//! Installation of one verified canonical group transition into a scheme's
//! tables: a kept group's delta writes only its touched member rows and its
//! header's counts; a retired group removes its rows; a born or revived
//! group writes its initial members.
use std::collections::BTreeSet;

use worth_foundational::facade::AggregateIdentity;

use crate::contracts::aggregate_identity::transition::group::delta::AggregateGroupChange;
use crate::contracts::aggregate_identity::transition::group::model::AggregateGroupMember;
use crate::contracts::aggregate_identity::transition::group::model::AggregateMemberRole as Role;
use crate::contracts::aggregate_identity::transition::group::model::CanonicalGroupMemberIdentity as Name;
use crate::contracts::aggregate_identity::transition::group::state_view::{
    AggregateGroupHeader, AggregateGroupRoleCounts,
};
use crate::contracts::graph_member::NativeMemberKey;
use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::tiered::NamingReadScope;

use super::group_rows::{GroupMemberKey, GroupOwnerRow, ROLES};
use super::scheme_groups::SchemeGroups;
use super::CommittedGroupTransition;

impl SchemeGroups {
    /// Every member row key of live group `group`, ascending.
    ///
    /// Complexity: O(M + log N): one walk of the group's member range.
    pub(super) fn member_keys(
        &self,
        group: AggregateIdentity,
    ) -> Result<Vec<GroupMemberKey>, Cause> {
        let mut keys = Vec::new();
        self.scan_members(group, None, |key, _| {
            keys.push(key);
            Ok(true)
        })?;
        Ok(keys)
    }

    /// Visits `group`'s member rows holding `role` (every role when `None`),
    /// ascending by role then name, until `visit` returns `false`.
    ///
    /// Complexity: O(log N + visited rows).
    pub(super) fn scan_members(
        &self,
        group: AggregateIdentity,
        role: Option<Role>,
        visit: impl FnMut(GroupMemberKey, &NativeMemberKey) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        self.scan_members_funded(group, role, &NamingReadScope::new(), visit)
    }

    pub(super) fn scan_members_funded(
        &self,
        group: AggregateIdentity,
        role: Option<Role>,
        scope: &NamingReadScope<'_>,
        mut visit: impl FnMut(GroupMemberKey, &NativeMemberKey) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        let lower = self.key(GroupMemberKey::least(group, role.unwrap_or(ROLES[0])));
        let mut prefix = self.members.current.row_key(&lower);
        // Drop the name (and, for every role, the role byte) from the seek key.
        prefix.truncate(prefix.len() - 33 - usize::from(role.is_none()));
        self.members
            .scan(&lower, &prefix, scope, |(_, key), carrier| {
                visit(key, &carrier)
            })
    }

    /// Applies one transition of `commit` that the scheme verified.
    ///
    /// Complexity: O(touched members * log N), plus each retired group's
    /// member rows.
    pub(super) fn install(
        &mut self,
        commit: CommitId,
        committed: &CommittedGroupTransition,
    ) -> Result<(), Cause> {
        let transition = &committed.transition;
        for retired in &transition.retired {
            self.remove_group(commit, *retired)?;
            self.retired.set(commit, self.key(*retired), None, Some(()));
        }
        // Every departure before any arrival: a member moving between two
        // groups of the scheme ends in its new group.
        let mut kept = Vec::new();
        for assignment in &transition.assignments {
            if let AggregateGroupChange::Kept(delta) = &assignment.change {
                let header = self.live.get(&self.key(assignment.identity))?;
                let prior = header.ok_or(Cause::Damaged)?;
                let mut header = prior.value.clone();
                let leaving = delta
                    .removed()
                    .chain(delta.upserted().map(|(name, _)| name));
                for name in leaving {
                    if let Some(role) = self.release(commit, assignment.identity, name.clone())? {
                        header.counts.remove(role).ok_or(Cause::Damaged)?;
                    }
                }
                kept.push((prior, header));
            }
        }
        let mut kept = kept.into_iter();
        for assignment in &transition.assignments {
            let identity = assignment.identity;
            match &assignment.change {
                AggregateGroupChange::Kept(delta) => {
                    let (prior, mut header) = kept.next().ok_or(Cause::Damaged)?;
                    for (name, member) in delta.upserted() {
                        self.join(commit, identity, name.clone(), member);
                        header.counts.add(member.role);
                    }
                    self.live
                        .set(commit, self.key(identity), Some(prior), Some(header));
                }
                AggregateGroupChange::Born(members) | AggregateGroupChange::Revived(members) => {
                    let key = self.key(identity);
                    if let Some(prior) = self.retired.get(&key)? {
                        self.retired.set(commit, key.clone(), Some(prior), None);
                    }
                    for (name, member) in members.iter() {
                        self.join(commit, identity, name.clone(), member);
                    }
                    let header = AggregateGroupHeader {
                        identity,
                        anchor: assignment.anchor.clone(),
                        sources: assignment.sources.clone(),
                        counts: AggregateGroupRoleCounts::of_members(members),
                    };
                    self.live.set(commit, key, None, Some(header));
                }
            }
        }
        Ok(())
    }

    /// Removes `name`'s rows from `group`; returns its role there, or `None`
    /// when it was not `group`'s member.
    fn release(
        &mut self,
        commit: CommitId,
        group: AggregateIdentity,
        name: Name,
    ) -> Result<Option<Role>, Cause> {
        let owner_key = self.key(name.clone());
        let Some(owner) = self.member_owner.get(&owner_key)? else {
            return Ok(None);
        };
        let GroupOwnerRow { group: held, role } = owner.value;
        if held != group {
            return Ok(None);
        }
        let member = self.key(GroupMemberKey { group, role, name });
        let carrier = self.members.get(&member)?;
        self.member_owner.set(commit, owner_key, Some(owner), None);
        self.members.set(commit, member, carrier, None);
        Ok(Some(role))
    }

    /// Writes the rows of a `name` no group holds.
    fn join(
        &mut self,
        commit: CommitId,
        group: AggregateIdentity,
        name: Name,
        member: &AggregateGroupMember,
    ) {
        let (role, carrier) = (member.role, member.carrier.clone());
        let row = self.key(GroupMemberKey {
            group,
            role,
            name: name.clone(),
        });
        self.members.set(commit, row, None, Some(carrier));
        let owner = GroupOwnerRow { group, role };
        self.member_owner
            .set(commit, self.key(name), None, Some(owner));
    }

    /// Removes a retired group's header, member rows and owned owner rows.
    fn remove_group(&mut self, commit: CommitId, group: AggregateIdentity) -> Result<(), Cause> {
        let names: BTreeSet<Name> = self
            .member_keys(group)?
            .into_iter()
            .map(|key| key.name)
            .collect();
        for name in names {
            self.release(commit, group, name)?;
        }
        let key = self.key(group);
        let header = self.live.get(&key)?;
        self.live.set(commit, key, header, None);
        Ok(())
    }
}
