//! Reverse dependencies of live postures, maintained under the live lock.
//! A change can first diverge from the previous reach only at a row in a
//! reached lane or a change to the holders of a referenced parent grant.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::Audience;
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::Watch;
use crate::shown::Transition;
use crate::Error;
use worth_relational::Schema;
use worth_relational::{posture_lanes, upcoming, AuthorityPosture};
use worth_relational::{ClusterSpec, DisclosureInput, SystemCluster};
use worth_relational::{DbRoot, Step};
use worth_relational::{GrantReach, Lane};

/// The watch already stores its principal and branch. Only indirect
/// dependencies and future boundaries need additional storage.
#[derive(Eq, PartialEq)]
pub(super) struct Inputs {
    subjects: Box<[EntityId]>,
    parents: Box<[EntityId]>,
    pub(super) next: Option<Timestamp>,
}

pub(super) struct Observation {
    pub(super) posture: AuthorityPosture,
    pub(super) inputs: Option<Box<Inputs>>,
}

pub(super) fn observe(
    root: &DbRoot,
    schema: &Schema,
    audience: Audience,
    entry: bool,
) -> Result<Observation, Error> {
    let head = root.head(audience.branch())?;
    let (posture, reached) = posture_lanes(root, schema.policy(), audience, &head)?;
    let lanes = root.authority.of(&root.home_rows)?;
    let next = if entry {
        super::entry::first_loss(
            root,
            schema,
            audience,
            reached.boundaries(lanes, audience.at()),
        )?
    } else {
        upcoming(lanes, &reached, audience.at())
    };
    let mut subjects = Vec::new();
    let mut parents = Vec::new();
    for lane in reached.lanes {
        // GrantReach always visits both the subject and its lane on this branch.
        if let Lane::Subject(subject) = lane
            && subject != audience.principal()
        {
            subjects.push(subject);
        }
        for (_, row) in lanes.for_lane(&reached.local, lane).lane(lane) {
            if let GrantReach::Parent(id) = row.reach {
                // Even a missing parent may be restored on a later commit.
                parents.push(id);
            }
        }
    }
    parents.sort_unstable();
    parents.dedup();
    let inputs = (!subjects.is_empty() || !parents.is_empty() || next.is_some()).then(|| {
        Box::new(Inputs {
            subjects: subjects.into_boxed_slice(),
            parents: parents.into_boxed_slice(),
            next,
        })
    });
    Ok(Observation { posture, inputs })
}

#[derive(Default)]
pub(super) struct WatchIndex {
    // One entry serves both lanes. A subject change spans all its branches,
    // a branch grant spans only the exact (subject, branch) prefix.
    subjects: BTreeSet<(EntityId, BranchId, u64)>,
    parents: BTreeMap<EntityId, BTreeSet<(BranchId, u64)>>,
    deadlines: BTreeSet<(Timestamp, u64)>,
    retry: BTreeSet<u64>,
}

impl WatchIndex {
    pub(super) fn register(&mut self, id: u64, watch: &Watch) {
        self.subjects
            .insert((watch.reader.principal(), watch.branch, id));
        if let Some(inputs) = &watch.inputs {
            for &subject in &inputs.subjects {
                self.subjects.insert((subject, watch.branch, id));
            }
            for &parent in &inputs.parents {
                self.parents
                    .entry(parent)
                    .or_default()
                    .insert((watch.branch, id));
            }
            if let Some(at) = inputs.next {
                self.deadlines.insert((at, id));
            }
        }
    }

    pub(super) fn retire(&mut self, id: u64, watch: &Watch) {
        self.retry.remove(&id);
        self.subjects
            .remove(&(watch.reader.principal(), watch.branch, id));
        if let Some(inputs) = &watch.inputs {
            for &subject in &inputs.subjects {
                self.subjects.remove(&(subject, watch.branch, id));
            }
            for parent in &inputs.parents {
                if let Some(ids) = self.parents.get_mut(parent) {
                    ids.remove(&(watch.branch, id));
                    if ids.is_empty() {
                        self.parents.remove(parent);
                    }
                }
            }
            if let Some(at) = inputs.next {
                self.deadlines.remove(&(at, id));
            }
        }
    }

    fn watching(&self, lane: Lane) -> impl Iterator<Item = u64> + '_ {
        let (subject, first, last) = match lane {
            Lane::Subject(s) => (s, BranchId::new(0), BranchId::new(u64::MAX)),
            Lane::SubjectOn(s, branch) => (s, branch, branch),
        };
        self.subjects
            .range((subject, first, 0)..=(subject, last, u64::MAX))
            .map(|&(_, _, id)| id)
    }

    pub(super) fn update(
        &mut self,
        id: u64,
        watch: &mut Watch,
        state: Option<Observation>,
    ) -> Option<AuthorityPosture> {
        let Some(Observation { posture, inputs }) = state else {
            // Retain the last good dependencies, but never rely on them
            // until the failed observation has been retried.
            self.retry.insert(id);
            return None;
        };
        if inputs == watch.inputs {
            self.retry.remove(&id);
        } else {
            self.retire(id, watch);
            watch.inputs = inputs;
            self.register(id, watch);
        }
        Some(posture)
    }

    /// Only principal status and grant writes narrow. A group grant also
    /// reaches every transitive member. Membership edits, branch planes,
    /// mixed relation moves and unknown inputs use the full scan.
    pub(super) fn affected_watches(
        &self,
        transition: &Transition,
        at: Timestamp,
    ) -> Option<BTreeSet<u64>> {
        let (before, after) = (&transition.before, &transition.after);
        let change = transition.change.as_ref()?;
        if !change.authority || !change.branches.is_empty() {
            return None;
        }
        let old = before.authority.of(&before.home_rows).ok()?;
        let new = after.authority.of(&after.home_rows).ok()?;
        let mut ids = self.retry.clone();
        ids.extend(self.deadlines.range(..=(at, u64::MAX)).map(|&(_, id)| id));
        let mut parents = BTreeMap::new();
        for step in &transition.staged.steps {
            match step {
                Step::Home { writes, .. } => {
                    for write in writes {
                        let key = &write.key;
                        if ClusterSpec::of(key).ok()?.disclosure != DisclosureInput::Decides {
                            continue;
                        }
                        if key.cluster() != SystemCluster::Principals.id()
                            && key.cluster() != SystemCluster::HomeGrants.id()
                        {
                            return None;
                        }
                        // Include the former holder on revocation or reassignment.
                        let previous = old.placement(&before.home_rows, key).ok()?;
                        let current = new.placement(&after.home_rows, key).ok()?;
                        if previous != current
                            && let Some(Lane::SubjectOn(_, branch)) = previous.or(current)
                            && let Some(watches) = self.parents.get(&key.item())
                        {
                            if branch == worth_relational::MAIN {
                                ids.extend(watches.iter().map(|(_, id)| id));
                            } else {
                                ids.extend(
                                    watches
                                        .range((branch, 0)..=(branch, u64::MAX))
                                        .map(|(_, id)| id),
                                );
                            }
                        }
                        for lane in [previous, current].into_iter().flatten() {
                            ids.extend(self.watching(lane));
                        }
                        if key.cluster() == SystemCluster::HomeGrants.id()
                            && let Some(watches) = self.parents.get(&key.item())
                        {
                            parents.insert(key.item(), watches);
                        }
                    }
                }
                Step::Ref(branch, Some(reference)) => {
                    if before.branches.get(branch)?.sharing != reference.sharing {
                        return None;
                    }
                }
                Step::Graph(_) | Step::Derived(..) => {}
                Step::Ref(_, None) | Step::DropPlane(_) | Step::Fork(..) | Step::Incarnation(_) => {
                    return None
                }
            }
        }
        // Forks copy grant IDs. A changed row always affects its own lane,
        // but a parent edge reaches distinct subjects, regardless of how
        // many targets install the same grant for each subject.
        for (grant, watches) in parents {
            let before = old.holders_of(grant).collect::<BTreeSet<_>>();
            let after = new.holders_of(grant).collect::<BTreeSet<_>>();
            if before != after {
                ids.extend(watches.iter().map(|(_, id)| id));
            }
        }
        Some(ids)
    }
}
