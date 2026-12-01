//! What two branches hold, and what a merge of them does, without the Home.
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAIN: usize = 0;
pub(super) const ECO: usize = 1;

/// The model's bound on commits (`MAXIMUM_REVISION` of WorkflowMerge.qnt).
pub(super) const COMMITS: u64 = 12;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Instance {
    /// Each stage, by the commit that ran it.
    pub(super) steps: BTreeSet<u64>,
    /// The revision of the field its approval read.
    pub(super) approved_at: Option<u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Tip {
    pub(super) value: u64,
    revision: u64,
    pub(super) instances: BTreeMap<u64, Instance>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Conflict {
    Diverged,
    Stale,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Merge {
    AlreadyCurrent,
    Conflicted(BTreeSet<Conflict>),
    Merged,
}

enum Verdict {
    Keep,
    Carry,
    Diverged,
    Stale,
}

#[derive(Clone, Debug)]
pub(super) struct Model {
    pub(super) tips: [Tip; 2],
    /// The last commit of each branch.
    heads: [u64; 2],
    base: (u64, Tip),
    pub(super) cut: bool,
    pub(super) clock: u64,
    /// Instances by the branch that runs them.
    runs: BTreeSet<(usize, u64)>,
}

impl Model {
    pub(super) fn new() -> Self {
        Self {
            tips: [Tip::default(), Tip::default()],
            heads: [0, 0],
            base: (0, Tip::default()),
            cut: false,
            clock: 1,
            runs: BTreeSet::new(),
        }
    }

    fn commit(&mut self, branch: usize) -> u64 {
        let at = self.clock;
        self.heads[branch] = at;
        self.clock += 1;
        at
    }

    pub(super) fn fork(&mut self) {
        self.cut = true;
        self.tips[ECO] = self.tips[MAIN].clone();
        self.heads[ECO] = self.heads[MAIN];
        self.base = (self.heads[MAIN], self.tips[MAIN].clone());
    }

    pub(super) fn enroll(&mut self, branch: usize) -> u64 {
        let id = self.commit(branch);
        let instance = Instance {
            steps: BTreeSet::from([id]),
            approved_at: None,
        };
        self.tips[branch].instances.insert(id, instance);
        self.runs.insert((branch, id));
        id
    }

    pub(super) fn advance(&mut self, branch: usize, id: u64) {
        let step = self.commit(branch);
        self.instance(branch, id).steps.insert(step);
    }

    pub(super) fn approve(&mut self, branch: usize, id: u64) {
        self.advance(branch, id);
        let read = self.tips[branch].revision;
        self.instance(branch, id).approved_at = Some(read);
    }

    fn instance(&mut self, branch: usize, id: u64) -> &mut Instance {
        let held = self.tips[branch].instances.get_mut(&id);
        held.expect("the branch holds the instance")
    }

    pub(super) fn edit(&mut self, branch: usize) {
        let at = self.commit(branch);
        let tip = &mut self.tips[branch];
        (tip.value, tip.revision) = (1 - tip.value, at);
    }

    /// Instances `branch` runs that ran `steps` stages.
    pub(super) fn running(&self, branch: usize, steps: usize) -> Vec<u64> {
        let of = |(id, held): (&u64, &Instance)| {
            (held.steps.len() == steps && self.runs.contains(&(branch, *id))).then_some(*id)
        };
        self.tips[branch].instances.iter().filter_map(of).collect()
    }

    pub(super) fn merge(&mut self, into: usize, from: usize) -> Merge {
        if self.heads[from] == self.base.0 {
            return Merge::AlreadyCurrent;
        }
        let [target, source] = [into, from].map(|of| self.tips[of].clone());
        let base = &self.base.1;
        let ids = target.instances.keys().chain(source.instances.keys());
        let (mut conflicts, mut carried) = (BTreeSet::new(), Vec::new());
        for id in ids.collect::<BTreeSet<_>>() {
            match verdict(&target, &source, base, *id) {
                Verdict::Keep => {}
                Verdict::Carry => carried.push(*id),
                Verdict::Diverged => drop(conflicts.insert(Conflict::Diverged)),
                Verdict::Stale => drop(conflicts.insert(Conflict::Stale)),
            }
        }
        // Of two values, two edits away from one base are to the same.
        let edited = target.value != base.value;
        if !conflicts.is_empty() {
            return Merge::Conflicted(conflicts);
        }
        self.base = (self.heads[from], source.clone());
        let at = self.commit(into);
        let tip = &mut self.tips[into];
        for id in carried {
            let history = source.instances[&id].clone();
            if tip.instances.insert(id, history).is_none() {
                self.runs.insert((into, id));
            }
        }
        if !edited && source.value != tip.value {
            (tip.value, tip.revision) = (source.value, at);
        }
        Merge::Merged
    }
}

fn verdict(target: &Tip, source: &Tip, base: &Tip, id: u64) -> Verdict {
    let [at_target, at_source, at_base] =
        [target, source, base].map(|side| side.instances.get(&id));
    let changed = (at_target != at_base, at_source != at_base);
    let holder = match changed {
        _ if at_target == at_source => return Verdict::Keep,
        (true, true) => return Verdict::Diverged,
        (true, false) => (at_target, target, source),
        (false, true) => {
            // Every instance is of one document, and none of them ends.
            if at_target.is_none() && !target.instances.is_empty() {
                return Verdict::Diverged;
            }
            (at_source, source, target)
        }
        (false, false) => return Verdict::Keep,
    };
    let (held, holder, other) = holder;
    let carried = changed.1;
    let stale =
        held.and_then(|held| held.approved_at)
            .is_some_and(|read| match holder.revision == read {
                true => other.revision != base.revision,
                false => carried,
            });
    match (stale, carried) {
        (true, _) => Verdict::Stale,
        (false, true) => Verdict::Carry,
        (false, false) => Verdict::Keep,
    }
}
