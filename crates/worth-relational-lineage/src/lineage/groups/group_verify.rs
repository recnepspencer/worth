//! Structural verification of one scheme's committed transition against the
//! branch's group posture, reading only the rows the transition names: a
//! kept group's delta must remove current members, change every member it
//! upserts and keep the group nonempty; an entering member must leave its
//! current group in the same transition.

use std::collections::{BTreeMap, BTreeSet};

use crate::contracts::aggregate_identity::group_lineage::AggregateGroupLineageEvent as Event;
use worth_foundational::facade::AggregateIdentity;

use crate::contracts::aggregate_identity::transition::group::delta::{
    AggregateGroupChange, AggregateGroupMemberDelta,
};
use crate::contracts::aggregate_identity::transition::group::model::AggregateGroupOrigin;
use crate::contracts::aggregate_identity::transition::group::model::CanonicalGroupMemberIdentity;

use super::denial::GroupStateDenial;
use super::group_rows::GroupMemberKey;
use super::scheme_groups::SchemeGroups;
use super::{CommittedGroupTransition, GroupTransitionKind};
use crate::lineage::tiered::NamingReadScope;

/// Complexity: O(T log N) for T named groups and touched members, plus each
/// retired group's member rows (preflighted before durable append).
pub(super) fn verify(
    groups: &SchemeGroups,
    committed: &CommittedGroupTransition,
    scope: &NamingReadScope<'_>,
) -> Result<(), GroupStateDenial> {
    let check = Check {
        groups,
        scheme_id: committed.scheme_id(),
        scope,
    };
    if groups.rule != committed.scheme.rule() {
        return Err(GroupStateDenial::RuleChanged {
            scheme_id: check.scheme_id.to_owned(),
        });
    }
    let transition = &committed.transition;
    for retired in &transition.retired {
        scope.admit_fault(1, 256)?;
        check.retiring(*retired)?;
    }
    let mut moves = Moves::default();
    let mut touched = transition.retired.clone();
    for assignment in &transition.assignments {
        scope.admit_fault(1, 256)?;
        let identity = assignment.identity;
        for name in assignment.touched_members() {
            scope.admit_fault(1, 0)?;
            if matches!(name, CanonicalGroupMemberIdentity::ProjectedCase { .. }) {
                check.projected_key(identity, name)?;
            }
        }
        let key = groups.key(identity);
        let header = groups.live.get_funded(&key, scope)?;
        let retired = groups.retired.get_funded(&key, scope)?.is_some();
        let lawful = match assignment.origin() {
            AggregateGroupOrigin::Kept => {
                header.is_some() && !transition.retired.contains(&identity)
            }
            AggregateGroupOrigin::Born => header.is_none() && !retired,
            AggregateGroupOrigin::Revived => retired && header.is_none(),
        };
        if !lawful {
            return Err(check.posture(identity, "origin contradicts the branch's group state"));
        }
        if !touched.insert(identity) {
            return Err(check.posture(identity, "one group is assigned twice"));
        }
        match &assignment.change {
            AggregateGroupChange::Kept(delta) => {
                let size = header.map_or(0, |header| header.counts.total());
                check.kept(identity, size, delta, &mut moves)?;
            }
            AggregateGroupChange::Born(members) | AggregateGroupChange::Revived(members) => {
                if members.is_empty() {
                    return Err(check.empty(identity));
                }
                for (name, _) in members.iter() {
                    scope.admit_fault(1, 512)?;
                    moves
                        .enter(name.clone(), identity)
                        .map_err(|name| check.overlap(name))?;
                }
            }
        }
    }
    // An entering member must leave its current group in this transition.
    for member in moves.entering.keys() {
        if let Some(owner) = groups
            .member_owner
            .get_funded(&groups.key(member.clone()), scope)?
            && !transition.retired.contains(&owner.group)
            && !moves.released.contains(&(owner.group, member.clone()))
        {
            return Err(check.overlap(member.clone()));
        }
    }
    verify_events(groups, committed, scope)
}

/// Members a transition moves: those kept groups release, and those
/// entering a group.
#[derive(Default)]
struct Moves {
    released: BTreeSet<(AggregateIdentity, CanonicalGroupMemberIdentity)>,
    entering: BTreeMap<CanonicalGroupMemberIdentity, AggregateIdentity>,
}

impl Moves {
    /// Records `name` entering `group`; refuses a member entering twice.
    fn enter(
        &mut self,
        name: CanonicalGroupMemberIdentity,
        group: AggregateIdentity,
    ) -> Result<(), CanonicalGroupMemberIdentity> {
        match self.entering.insert(name.clone(), group) {
            Some(_) => Err(name),
            None => Ok(()),
        }
    }
}

/// One scheme's verification reads and typed refusals.
struct Check<'g> {
    groups: &'g SchemeGroups,
    scheme_id: &'g str,
    scope: &'g NamingReadScope<'g>,
}

impl Check<'_> {
    fn posture(&self, group: AggregateIdentity, detail: &'static str) -> GroupStateDenial {
        GroupStateDenial::GroupPosture {
            scheme_id: self.scheme_id.to_owned(),
            group,
            detail,
        }
    }

    fn projected_key(
        &self,
        group: AggregateIdentity,
        name: &CanonicalGroupMemberIdentity,
    ) -> Result<(), GroupStateDenial> {
        use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause;
        use crate::lineage::naming_pages::{logical_key_limit, tables};

        let representative = self.groups.key(GroupMemberKey {
            group,
            role: crate::contracts::aggregate_identity::transition::group::model::AggregateMemberRole::Interior,
            name: name.clone(),
        });
        let length = self.groups.members.longest_row_key(representative).len();
        let limit = logical_key_limit(Some(tables::GROUP_MEMBERS));
        if length > limit {
            return Err(RelationalStorageUnavailableCause::LimitExceeded {
                length: length as u64,
                limit: limit as u64,
            }
            .into());
        }
        Ok(())
    }

    fn overlap(&self, member: CanonicalGroupMemberIdentity) -> GroupStateDenial {
        GroupStateDenial::MemberOverlap {
            scheme_id: self.scheme_id.to_owned(),
            member,
        }
    }

    fn empty(&self, group: AggregateIdentity) -> GroupStateDenial {
        GroupStateDenial::EmptyGroup {
            scheme_id: self.scheme_id.to_owned(),
            group,
        }
    }

    /// A retiring group must be live; every departing member's rows are
    /// preflighted so damaged cold group pages refuse before durable append.
    fn retiring(&self, group: AggregateIdentity) -> Result<(), GroupStateDenial> {
        let groups = self.groups;
        if groups
            .live
            .get_funded(&groups.key(group), self.scope)?
            .is_none()
        {
            return Err(self.posture(group, "only a live group retires"));
        }
        groups.scan_members_funded(group, None, self.scope, |key, _| {
            groups
                .member_owner
                .get_funded(&groups.key(key.name), self.scope)?;
            Ok(true)
        })?;
        Ok(())
    }

    /// A kept group's delta removes current members, changes every current
    /// member it upserts, and leaves the group nonempty.
    ///
    /// Complexity: O(delta * log N).
    fn kept(
        &self,
        identity: AggregateIdentity,
        mut size: u64,
        delta: &AggregateGroupMemberDelta,
        moves: &mut Moves,
    ) -> Result<(), GroupStateDenial> {
        let groups = self.groups;
        for name in delta.removed() {
            self.scope.admit_fault(1, 512)?;
            match groups
                .member_owner
                .get_funded(&groups.key(name.clone()), self.scope)?
                .as_deref()
            {
                Some(owner) if owner.group == identity => {
                    let held = GroupMemberKey {
                        group: identity,
                        role: owner.role,
                        name: name.clone(),
                    };
                    groups.members.get_funded(&groups.key(held), self.scope)?;
                    moves.released.insert((identity, name.clone()));
                    size = size.saturating_sub(1);
                }
                _ => return Err(self.posture(identity, "a kept group removes a non-member")),
            }
        }
        for (name, member) in delta.upserted() {
            self.scope.admit_fault(1, 512)?;
            match groups
                .member_owner
                .get_funded(&groups.key(name.clone()), self.scope)?
                .as_deref()
            {
                Some(owner) if owner.group == identity => {
                    let held = GroupMemberKey {
                        group: identity,
                        role: owner.role,
                        name: name.clone(),
                    };
                    let carrier = groups.members.get_funded(&groups.key(held), self.scope)?;
                    let same = carrier.is_some_and(|carrier| carrier.value == member.carrier);
                    if owner.role == member.role && same {
                        return Err(
                            self.posture(identity, "a kept delta repeats an unchanged member")
                        );
                    }
                }
                _ => {
                    size += 1;
                    moves
                        .enter(name.clone(), identity)
                        .map_err(|name| self.overlap(name))?;
                }
            }
        }
        if size == 0 {
            return Err(self.empty(identity));
        }
        Ok(())
    }
}

fn verify_events(
    groups: &SchemeGroups,
    committed: &CommittedGroupTransition,
    scope: &NamingReadScope<'_>,
) -> Result<(), GroupStateDenial> {
    let mismatch = |detail| GroupStateDenial::EventMismatch {
        scheme_id: committed.scheme_id().to_owned(),
        detail,
    };
    let transition = &committed.transition;
    let entries = transition
        .assignments
        .len()
        .saturating_add(transition.retired.len()) as u64;
    scope.admit_fault(entries, entries.saturating_mul(512))?;
    let assigned: BTreeSet<_> = transition.assignments.iter().map(|a| a.identity).collect();
    let mut implied = BTreeSet::new();
    for assignment in &transition.assignments {
        match assignment.origin() {
            AggregateGroupOrigin::Born => implied.insert(Event::Born {
                group: assignment.identity,
            }),
            AggregateGroupOrigin::Revived => implied.insert(Event::Revived {
                group: assignment.identity,
            }),
            AggregateGroupOrigin::Kept => false,
        };
    }
    implied.extend(
        transition
            .retired
            .iter()
            .map(|group| Event::Retired { group: *group }),
    );
    for event in &transition.lineage {
        scope.admit_fault(1, 0)?;
        match *event {
            Event::SplitFrom { fragment, source } => {
                let lawful = committed.kind == GroupTransitionKind::Partition
                    && assigned.contains(&fragment)
                    && fragment != source
                    && groups
                        .live
                        .get_funded(&groups.key(source), scope)?
                        .is_some();
                if !lawful {
                    return Err(mismatch(
                        "a split edge must leave a live group for a next-state group",
                    ));
                }
            }
            Event::MergedInto { absorbed, keeper } => {
                let lawful = committed.kind == GroupTransitionKind::Partition
                    && transition.retired.contains(&absorbed)
                    && assigned.contains(&keeper);
                if !lawful {
                    return Err(mismatch(
                        "a merge edge must leave a retired group for a next-state group",
                    ));
                }
            }
            Event::Born { .. } | Event::Revived { .. } | Event::Retired { .. } => {
                if !implied.remove(event) {
                    return Err(mismatch("a lifecycle event the outcome does not imply"));
                }
            }
        }
    }
    if !implied.is_empty() {
        return Err(mismatch(
            "the outcome implies a lifecycle event the commit omits",
        ));
    }
    Ok(())
}
