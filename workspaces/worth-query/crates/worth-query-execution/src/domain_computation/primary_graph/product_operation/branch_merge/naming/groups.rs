//! Reconcile only the group partitions the compared histories changed.

use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AggregateIdentity as Group;
use worth_merge_algebra::naming::NamingVerdict;
use worth_merge_algebra::naming_replay::decide_binding;
use worth_relational::facade::aggregate_identity::{
    AggregateGroupScheme, AggregateMemberRole, CanonicalGroupMemberIdentity,
    CommittedGroupTransition,
};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::lineage::{
    CommitNamingPlan, PersistentNameIdentity as Member, PersistentNameKey as Key,
};

use super::super::derived_touches::DerivedTouches;
use super::super::draft::DraftBasis;
use super::super::resolution::WorthQueryNamingResolutionPosture as Posture;
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::history::NamingHistory;

type Roster = Vec<(Member, AggregateMemberRole)>;
/// Absence is unrecorded, an empty slot a retired name, and a roster live.
type Partition = BTreeMap<Group, Option<Roster>>;

#[derive(Default)]
pub(super) struct GroupTouches(BTreeMap<String, GroupScope>);

struct GroupScope {
    scheme: AggregateGroupScheme,
    groups: BTreeSet<Group>,
}

impl GroupTouches {
    pub(super) fn note(&mut self, recorded: CommittedGroupTransition) {
        // Automatic group schemes are recomputed from native graph mutations.
        if recorded.scheme.id().is_automatic() {
            return;
        }
        let scope = self
            .0
            .entry(recorded.scheme_id().to_owned())
            .or_insert_with(|| GroupScope {
                scheme: recorded.scheme,
                groups: BTreeSet::new(),
            });
        scope.groups.extend(recorded.transition.retired);
        scope.groups.extend(
            recorded
                .transition
                .assignments
                .into_iter()
                .map(|group| group.identity),
        );
    }

    pub(super) fn extend(&mut self, other: Self) {
        for (id, scope) in other.0 {
            self.0
                .entry(id)
                .and_modify(|held| held.groups.extend(&scope.groups))
                .or_insert(scope);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn difference(
        self,
        history: NamingHistory<'_>,
        (from, to): (
            &AdmittedRelationalBranchBasis,
            &AdmittedRelationalBranchBasis,
        ),
    ) -> Result<BTreeSet<Key>, Denial> {
        let mut changed = BTreeSet::new();
        for scope in self.0.into_values() {
            let before = scope.read(history, from, &scope.groups, &BTreeSet::new())?;
            let after = scope.read(history, to, &scope.groups, &BTreeSet::new())?;
            changed.extend(
                scope
                    .groups
                    .into_iter()
                    .filter(|id| before.get(id) != after.get(id))
                    .map(Key::Group),
            );
        }
        Ok(changed)
    }

    pub(super) fn combine(
        self,
        basis: &DraftBasis<'_>,
        (target, source_basis, bases): (
            &AdmittedRelationalBranchBasis,
            &AdmittedRelationalBranchBasis,
            &[&AdmittedRelationalBranchBasis],
        ),
        plan: &mut CommitNamingPlan,
        conflicts: &mut BTreeSet<Key>,
    ) -> Result<BTreeSet<Key>, Denial> {
        let history = NamingHistory {
            runtime: basis.runtime,
            execution: basis.execution,
            derived: DerivedTouches::SetAside(basis.fresh),
        };
        let mut changed = BTreeSet::new();
        for scope in self.0.into_values() {
            let mut source = scope.read(history, source_basis, &scope.groups, &BTreeSet::new())?;
            let incoming_members = source
                .values()
                .flatten()
                .flatten()
                .map(|&(name, _)| name)
                .collect();
            let target = scope.read(history, target, &scope.groups, &incoming_members)?;
            let ids: BTreeSet<_> = scope.groups.iter().chain(target.keys()).copied().collect();
            let added: BTreeSet<_> = ids.difference(&scope.groups).copied().collect();
            if !added.is_empty() {
                source.extend(scope.read(history, source_basis, &added, &BTreeSet::new())?);
            }
            let bases = bases
                .iter()
                .map(|basis| scope.read(history, basis, &ids, &BTreeSet::new()))
                .collect::<Result<Vec<_>, _>>()?;
            let scopes = components(&ids, [&target, &source].into_iter().chain(&bases));
            let mut dissolve = Vec::new();
            let mut groups = Vec::new();
            for component in scopes {
                let verdict = scope_decision(&component, &target, &source, &bases);
                let name =
                    Key::Group(*component.first().expect("a named group starts a component"));
                let missing_tombstone = component
                    .iter()
                    .any(|id| source.get(id) == Some(&None) && !target.contains_key(id));
                let carry = match (verdict, basis.resolutions.naming(name)) {
                    (_, Some(Posture::KeepTargetLineage)) => false,
                    (NamingVerdict::Carry | NamingVerdict::Conflict, _) if missing_tombstone => {
                        conflicts.insert(name);
                        false
                    }
                    (NamingVerdict::Carry, _)
                    | (NamingVerdict::Conflict, Some(Posture::KeepSourceLineage)) => true,
                    (NamingVerdict::Conflict, None) => {
                        conflicts.insert(name);
                        false
                    }
                    _ => false,
                };
                if carry {
                    for id in component {
                        if target.get(&id) != source.get(&id) {
                            changed.insert(Key::Group(id));
                        }
                        if target.get(&id).is_some_and(Option::is_some) {
                            dissolve.push(id);
                        }
                        if let Some(Some(roster)) = source.get(&id) {
                            groups.push(roster.clone());
                        }
                    }
                }
            }
            if !dissolve.is_empty() || !groups.is_empty() {
                plan.declare_group_partition(scope.scheme, dissolve, groups);
            }
        }
        Ok(changed)
    }
}

impl GroupScope {
    fn read(
        &self,
        history: NamingHistory<'_>,
        basis: &AdmittedRelationalBranchBasis,
        groups: &BTreeSet<Group>,
        incoming_members: &BTreeSet<Member>,
    ) -> Result<Partition, Denial> {
        use worth_relational::facade::lineage::RelationalPersistentNameReadDenial;
        let result = history.runtime.with_persistent_groups_at_observation(
            history.execution,
            &basis.observation(),
            |state| {
                let Some(scheme) = state.scheme(self.scheme.id().as_str()) else {
                    return Ok(Partition::new());
                };
                let mut partition = Partition::new();
                let ids: BTreeSet<_> = groups
                    .iter()
                    .copied()
                    .chain(incoming_members.iter().filter_map(|&name| {
                        scheme.owner_of(&CanonicalGroupMemberIdentity::Entity(name))
                    }))
                    .collect();
                for id in ids {
                    if let Some(group) = scheme.group(&id) {
                        let mut roster = group
                            .members
                            .iter()
                            .map(|(member, attached)| {
                                let name = member
                                    .entity_name()
                                    .ok_or(Denial::NamingHistoryUnavailable)?;
                                Ok((*name, attached.role))
                            })
                            .collect::<Result<Roster, Denial>>()?;
                        roster.sort_unstable();
                        partition.insert(id, Some(roster));
                    } else if scheme.is_retired(&id) {
                        partition.insert(id, None);
                    }
                }
                Ok(partition)
            },
        );
        match result {
            Ok(groups) => groups,
            Err(RelationalPersistentNameReadDenial::EmptyBranch) => Ok(Partition::new()),
            Err(denial) => Err(super::history::naming_read_denial(denial)),
        }
    }
}

fn scope_decision(
    component: &BTreeSet<Group>,
    target: &Partition,
    source: &Partition,
    bases: &[Partition],
) -> NamingVerdict {
    let equal = |a: &Partition, b: &Partition| component.iter().all(|id| a.get(id) == b.get(id));
    decide_binding(
        bases.iter().any(|base| !equal(base, target)),
        bases.iter().any(|base| !equal(base, source)),
        equal(target, source),
    )
}

/// A member moved between differently named groups joins their decisions.
fn components<'a>(
    groups: &BTreeSet<Group>,
    partitions: impl Iterator<Item = &'a Partition>,
) -> Vec<BTreeSet<Group>> {
    let mut by_group = BTreeMap::<Group, BTreeSet<Member>>::new();
    let mut by_member = BTreeMap::<Member, BTreeSet<Group>>::new();
    for partition in partitions {
        for (&id, roster) in partition {
            for &(name, _) in roster.iter().flatten() {
                by_group.entry(id).or_default().insert(name);
                by_member.entry(name).or_default().insert(id);
            }
        }
    }
    let mut unseen = groups.clone();
    let mut connected = Vec::new();
    while let Some(first) = unseen.pop_first() {
        let mut component = BTreeSet::from([first]);
        let mut visiting = vec![first];
        while let Some(id) = visiting.pop() {
            for member in by_group.remove(&id).into_iter().flatten() {
                for neighbour in by_member.remove(&member).into_iter().flatten() {
                    if unseen.remove(&neighbour) {
                        component.insert(neighbour);
                        visiting.push(neighbour);
                    }
                }
            }
        }
        connected.push(component);
    }
    connected
}
