//! The naming index's view of verified, unpublished group transitions.

use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AggregateIdentity;

use super::name_observation_view::PersistentNameObservationView;
use super::name_resolution::{LiveCandidate, PathState};
use crate::contracts::aggregate_identity::group_lineage::AggregateGroupLineageEvent as Event;
use crate::contracts::aggregate_identity::transition::group::delta::AggregateGroupChange;
use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::lineage::data::name_resolution::{InvariantNameTarget, PersistentNameKey};
use crate::contracts::lineage::data::PersistentNameIdentity;
use crate::lineage::groups::CommittedGroupTransition;
use crate::lineage::index::Carriers;

#[derive(Default)]
pub struct PendingGroupNames {
    live: BTreeMap<AggregateIdentity, (String, Carriers)>,
    retired: BTreeMap<AggregateIdentity, Vec<PersistentNameKey>>,
    membership: BTreeMap<String, PendingMembership>,
}

#[derive(Default)]
struct PendingMembership {
    joined: BTreeMap<PersistentNameIdentity, AggregateIdentity>,
    left: BTreeSet<(AggregateIdentity, PersistentNameIdentity)>,
}

impl PendingGroupNames {
    /// Project the same carrier declarations and lineage edges that the
    /// committed name index ingests. Kept groups share their untouched carrier
    /// backing, and whole-group retirement needs no scan of former members.
    pub fn from_transitions<E>(
        committed: Option<PersistentNameObservationView<'_>>,
        transitions: &[CommittedGroupTransition],
        admit: &dyn Fn(u64, u64) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut names = Self::default();
        for transition in transitions {
            let scheme = transition.scheme_id();
            let delta = &transition.transition;
            admit(1, 512 + scheme.len() as u64)?;
            let membership = names.membership.entry(scheme.to_owned()).or_default();
            for &retired in &delta.retired {
                admit(1, 256)?;
                names.retired.insert(retired, Vec::new());
            }
            for &event in &delta.lineage {
                admit(1, 0)?;
                let (from, to) = match event {
                    Event::SplitFrom { fragment, source } => (source, fragment),
                    Event::MergedInto { absorbed, keeper } => (absorbed, keeper),
                    _ => continue,
                };
                if let Some(successors) = names.retired.get_mut(&from) {
                    admit(1, 128)?;
                    successors.push(PersistentNameKey::Group(to));
                }
            }
            for assignment in &delta.assignments {
                let group = assignment.identity;
                admit(1, 512 + scheme.len() as u64)?;
                let mut carriers = Carriers::new();
                match &assignment.change {
                    AggregateGroupChange::Kept(changes) => {
                        carriers = committed
                            .and_then(|view| {
                                view.index?
                                    .group_members_at(group, view.basis(), view.scope)
                                    .cloned()
                            })
                            .unwrap_or_default();
                        for member in changes.removed().filter_map(|name| name.entity_name()) {
                            admit_carrier_edit(&carriers, admit)?;
                            carriers.remove(member);
                            membership.left.insert((group, *member));
                        }
                        for member in changes
                            .upserted()
                            .filter_map(|(name, _)| name.entity_name())
                        {
                            admit_carrier_edit(&carriers, admit)?;
                            carriers.insert(*member);
                            membership.joined.insert(*member, group);
                        }
                    }
                    AggregateGroupChange::Born(members)
                    | AggregateGroupChange::Revived(members) => {
                        for member in members.iter().filter_map(|(name, _)| name.entity_name()) {
                            admit_carrier_edit(&carriers, admit)?;
                            carriers.insert(*member);
                            membership.joined.insert(*member, group);
                        }
                    }
                }
                names.live.insert(group, (scheme.to_owned(), carriers));
            }
        }
        for successors in names.retired.values_mut() {
            successors.sort_unstable();
            successors.dedup();
        }
        Ok(names)
    }

    pub fn scheme_of(&self, group: AggregateIdentity) -> Option<&str> {
        self.live.get(&group).map(|(scheme, _)| scheme.as_str())
    }

    pub fn group_of_member(
        &self,
        scheme: &str,
        member: PersistentNameIdentity,
        committed: Option<PersistentNameKey>,
    ) -> Option<PersistentNameKey> {
        let membership = self.membership.get(scheme)?;
        if let Some(group) = membership.joined.get(&member) {
            return Some(PersistentNameKey::Group(*group));
        }
        let PersistentNameKey::Group(group) = committed? else {
            return None;
        };
        (!self.retired.contains_key(&group) && !membership.left.contains(&(group, member)))
            .then_some(PersistentNameKey::Group(group))
    }

    pub fn touches_scheme(&self, scheme: &str) -> bool {
        self.membership.contains_key(scheme)
    }

    pub(super) fn state(
        &self,
        group: AggregateIdentity,
        commit: CommitId,
    ) -> Option<PathState<'_, InvariantNameTarget>> {
        if let Some((_, carriers)) = self.live.get(&group) {
            return Some(PathState::Live(LiveCandidate {
                target: InvariantNameTarget::Group { group },
                carriers: Some(carriers),
                side: None,
            }));
        }
        Some(PathState::Ended {
            since: commit,
            lineage: None,
            edges: self.retired.get(&group)?,
        })
    }
}

fn admit_carrier_edit<E>(
    carriers: &Carriers,
    admit: &dyn Fn(u64, u64) -> Result<(), E>,
) -> Result<(), E> {
    // An ordered-set edit copies at most its path and split siblings. Each
    // level has at most 64 digests per node. Include the member map entry.
    let levels = u64::from(usize::BITS - carriers.len().max(1).leading_zeros());
    admit(levels, levels.saturating_mul(6144).saturating_add(512))
}
