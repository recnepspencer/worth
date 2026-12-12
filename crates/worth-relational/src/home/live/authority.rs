//! Reverse dependencies of live postures, maintained under the live lock.
//! A change can first diverge from the previous reach only at a row in a
//! reached lane or a change to the holders of a referenced parent grant.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{Audience, RebacPolicy};
use worth_id::EntityId;
use worth_value::Timestamp;

use super::Watch;
use crate::commit::{DbRoot, Step};
use crate::constraints::{Lane, Reach};
use crate::home::shown::Transition;
use crate::rows::{ClusterSpec, DisclosureInput, SystemCluster};
use crate::view::{posture_lanes, upcoming, AuthorityPosture};
use crate::Error;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Input {
    Lane(Lane),
    Parent(EntityId),
}

#[derive(Eq, PartialEq)]
pub(super) struct Inputs {
    keys: Vec<Input>,
    next: Option<Timestamp>,
}

pub(super) fn observe(
    root: &DbRoot,
    policy: &RebacPolicy,
    audience: Audience,
) -> Result<(AuthorityPosture, Inputs), Error> {
    let head = root.head(audience.branch())?;
    let (posture, reached) = posture_lanes(root, policy, audience, &head)?;
    let lanes = root.authority.of(&root.home_rows)?;
    let next = upcoming(lanes, &reached, audience.at());
    let mut keys = Vec::with_capacity(reached.len());
    for lane in reached {
        keys.push(Input::Lane(lane));
        for (_, row) in lanes.lane(lane) {
            if let Reach::Parent(id) = row.reach {
                // Even a missing parent may be restored on a later commit.
                keys.push(Input::Parent(id));
            }
        }
    }
    keys.sort_unstable();
    keys.dedup();
    Ok((posture, Inputs { keys, next }))
}

#[derive(Default)]
pub(super) struct WatchIndex {
    by_input: BTreeMap<Input, BTreeSet<u64>>,
    deadlines: BTreeSet<(Timestamp, u64)>,
    retry: BTreeSet<u64>,
}

impl WatchIndex {
    pub(super) fn register(&mut self, id: u64, inputs: &Inputs) {
        for &key in &inputs.keys {
            self.by_input.entry(key).or_default().insert(id);
        }
        if let Some(at) = inputs.next {
            self.deadlines.insert((at, id));
        }
    }

    pub(super) fn retire(&mut self, id: u64, inputs: &Inputs) {
        self.retry.remove(&id);
        for key in &inputs.keys {
            if let Some(ids) = self.by_input.get_mut(key) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.by_input.remove(key);
                }
            }
        }
        if let Some(at) = inputs.next {
            self.deadlines.remove(&(at, id));
        }
    }

    pub(super) fn update(
        &mut self,
        id: u64,
        watch: &mut Watch,
        state: Option<(AuthorityPosture, Inputs)>,
    ) -> Option<AuthorityPosture> {
        let Some((posture, inputs)) = state else {
            // Retain the last good dependencies, but never rely on them
            // until the failed observation has been retried.
            self.retry.insert(id);
            return None;
        };
        if inputs == watch.inputs {
            self.retry.remove(&id);
        } else {
            self.retire(id, &watch.inputs);
            self.register(id, &inputs);
            watch.inputs = inputs;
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
        if !transition.change.authority || !transition.change.branches.is_empty() {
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
                        for lane in [old.placement(key), new.placement(key)]
                            .into_iter()
                            .flatten()
                        {
                            if let Some(watches) = self.by_input.get(&Input::Lane(lane)) {
                                ids.extend(watches);
                            }
                        }
                        if key.cluster() == SystemCluster::HomeGrants.id()
                            && let Some(watches) = self.by_input.get(&Input::Parent(key.item()))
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
                Step::Ref(_, None)
                | Step::DropPlane(_)
                | Step::NextBranch(_)
                | Step::Incarnation(_) => return None,
            }
        }
        // Forks copy grant IDs. A changed row always affects its own lane,
        // but a parent edge reaches distinct subjects, regardless of how
        // many targets install the same grant for each subject.
        for (grant, watches) in parents {
            let before = old.holders_of(grant).collect::<BTreeSet<_>>();
            let after = new.holders_of(grant).collect::<BTreeSet<_>>();
            if before != after {
                ids.extend(watches);
            }
        }
        Some(ids)
    }
}
