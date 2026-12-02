//! What two branches hold, and what a merge of them does, without the Home.
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAIN: usize = 0;
pub(super) const ECO: usize = 1;

/// The model's bound on commits (`MAXIMUM_REVISION` of WorkflowMerge.qnt).
pub(super) const COMMITS: u64 = 12;

/// What the approved operation writes (`APPROVED`).
pub(super) const APPROVED: u64 = 2;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Instance {
    pub(super) live: bool,
    /// Each stage, by the commit that ran it.
    pub(super) steps: BTreeSet<u64>,
    /// The revision of the field its approval read, until its operation ran.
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
    Field,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Merge {
    AlreadyCurrent,
    Conflicted(BTreeSet<Conflict>),
    Unperformed,
    Merged,
}

enum Verdict {
    Keep,
    Carry,
    Diverged,
    Stale,
    Unperformed,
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
            live: true,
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

    pub(super) fn cancel(&mut self, branch: usize, id: u64) {
        self.advance(branch, id);
        self.instance(branch, id).live = false;
    }

    /// Whether an approval of the instance opens its operation here.
    pub(super) fn opens(&self, branch: usize, id: u64) -> bool {
        let tip = &self.tips[branch];
        tip.instances[&id].approved_at == Some(tip.revision) && tip.value != APPROVED
    }

    pub(super) fn perform(&mut self, branch: usize, id: u64) {
        self.advance(branch, id);
        self.instance(branch, id).approved_at = None;
        let at = self.heads[branch];
        let tip = &mut self.tips[branch];
        (tip.value, tip.revision) = (APPROVED, at);
    }

    pub(super) fn holds_place(&self, branch: usize) -> bool {
        self.tips[branch].instances.values().any(|held| held.live)
    }

    fn instance(&mut self, branch: usize, id: u64) -> &mut Instance {
        let held = self.tips[branch].instances.get_mut(&id);
        held.expect("the branch holds the instance")
    }

    pub(super) fn edit(&mut self, branch: usize, value: u64) {
        let at = self.commit(branch);
        let tip = &mut self.tips[branch];
        (tip.value, tip.revision) = (value, at);
    }

    /// Live instances `branch` runs.
    pub(super) fn running(&self, branch: usize) -> Vec<u64> {
        let of = |(id, held): (&u64, &Instance)| {
            (held.live && self.runs.contains(&(branch, *id))).then_some(*id)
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
        let mut unperformed = false;
        for id in ids.collect::<BTreeSet<_>>() {
            let runs = self.runs.contains(&(into, *id));
            match verdict((&target, &source, base), *id, runs) {
                Verdict::Keep => {}
                Verdict::Carry => carried.push(*id),
                Verdict::Diverged => drop(conflicts.insert(Conflict::Diverged)),
                Verdict::Stale => drop(conflicts.insert(Conflict::Stale)),
                Verdict::Unperformed => unperformed = true,
            }
        }
        if unperformed {
            return Merge::Unperformed;
        }
        let edited = target.value != base.value;
        if edited && source.value != base.value && target.value != source.value {
            conflicts.insert(Conflict::Field);
        }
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

fn verdict((target, source, base): (&Tip, &Tip, &Tip), id: u64, runs: bool) -> Verdict {
    let [at_target, at_source, at_base] =
        [target, source, base].map(|side| side.instances.get(&id));
    let (held, holder, other, carried) = match (at_target != at_base, at_source != at_base) {
        _ if at_target == at_source => return Verdict::Keep,
        (false, false) => return Verdict::Keep,
        (true, true) => return Verdict::Diverged,
        (true, false) => (at_target, target, source, false),
        (false, true) => {
            let begins =
                at_source.is_some_and(|held| held.live) && !at_target.is_some_and(|held| held.live);
            if begins && occupied(target, source, id) {
                return Verdict::Diverged;
            }
            (at_source, source, target, true)
        }
    };
    let approved = held
        .filter(|held| held.live)
        .and_then(|held| held.approved_at);
    let edited = other.value != base.value;
    // Evidence that stands on its holder falls only where the merge changes the
    // value it read: the other side wrote another value.
    let stale = approved.is_some_and(|read| match holder.revision == read {
        true => edited && other.value != holder.value,
        false => carried || (other.revision == read && edited),
    });
    match (stale, carried) {
        (true, _) => Verdict::Stale,
        (false, false) => Verdict::Keep,
        (false, true) if approved.is_some() && (runs || at_target.is_none()) => {
            Verdict::Unperformed
        }
        (false, true) => Verdict::Carry,
    }
}

/// Every instance is of one document. One the source ended makes room.
fn occupied(target: &Tip, source: &Tip, id: u64) -> bool {
    let ended = |other: &u64| source.instances.get(other).is_some_and(|held| !held.live);
    let live = target.instances.iter().filter(|(_, held)| held.live);
    live.into_iter()
        .any(|(other, _)| *other != id && !ended(other))
}
