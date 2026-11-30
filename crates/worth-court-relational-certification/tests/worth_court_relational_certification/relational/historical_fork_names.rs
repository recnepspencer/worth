//! Names and groups on forks taken behind a branch's head, against a model that
//! copies a branch's whole naming state at every fork. The model knows nothing
//! of commits, cutoffs or sharing: it is what a fork must look like.
use std::collections::{BTreeMap, BTreeSet};

use crate::cost::relational::composed_world::World;
use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::lineage::{
    PersistentNameIdentity, PersistentNameKey, PersistentNameResolution, PersistentNameSelection,
};

const GROUP_SCHEME: &str = "probe.loop";

/// One branch's names and groups, copied outright.
#[derive(Clone, Default)]
struct Model {
    live: BTreeSet<String>,
    retired: BTreeSet<String>,
    /// The members grouped together, by their leader.
    group_of: BTreeMap<String, String>,
}

/// A basis some branch held, with the state it must still show.
#[derive(Clone)]
struct Held {
    basis: AdmittedRelationalBranchBasis,
    model: Model,
}

struct Court {
    world: World,
    branches: BTreeMap<String, Held>,
    held: Vec<Held>,
    keys: BTreeSet<String>,
    random: u64,
}

impl Court {
    fn new(seed: u64, world: World) -> Self {
        // A branch without a commit cannot be forked.
        let first = "key.first".to_owned();
        world.authored(&world.main(), &[first.clone()]);
        let basis = world.main();
        let model = Model {
            live: BTreeSet::from([first.clone()]),
            ..Model::default()
        };
        let main = Held { basis, model };
        Self {
            world,
            branches: BTreeMap::from([("main".to_owned(), main)]),
            held: Vec::new(),
            keys: BTreeSet::from([first]),
            random: seed,
        }
    }

    fn pick(&mut self, count: usize) -> usize {
        self.random = self
            .random
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.random >> 33) as usize % count
    }

    fn head(&self, branch: &str) -> AdmittedRelationalBranchBasis {
        match branch {
            "main" => self.world.main(),
            fork => self.world.branch(fork),
        }
    }

    /// Keeps the head before `step` moves it, so a later fork may go behind.
    fn commit(
        &mut self,
        branch: &str,
        step: impl FnOnce(&World, &AdmittedRelationalBranchBasis, &mut Model),
    ) {
        let before = self.branches[branch].clone();
        let mut model = before.model.clone();
        step(&self.world, &before.basis, &mut model);
        let after = Held {
            basis: self.head(branch),
            model,
        };
        self.branches.insert(branch.to_owned(), after);
        self.held.push(before);
    }

    fn step(&mut self, step: usize) {
        let names: Vec<String> = self.branches.keys().cloned().collect();
        let branch = names[self.pick(names.len())].clone();
        let live: Vec<String> = self.branches[&branch].model.live.iter().cloned().collect();
        match self.pick(8) {
            0 | 1 => {
                // A key may be born on several branches: names are derived, so
                // an ancestor's later birth and a fork's own one share a name.
                let key = format!("key.{}", self.pick(24));
                let model = &self.branches[&branch].model;
                if model.live.contains(&key) || model.retired.contains(&key) {
                    return;
                }
                self.keys.insert(key.clone());
                self.commit(&branch, |world, basis, model| {
                    world.authored(basis, &[key.clone()]);
                    model.live.insert(key);
                });
            }
            2 if live.len() > 4 => {
                let key = live[self.pick(live.len())].clone();
                let model = &self.branches[&branch].model;
                if model.group_of.contains_key(&key) {
                    return;
                }
                self.commit(&branch, |world, basis, model| {
                    world.retire(basis, World::authored_name(&key));
                    model.live.remove(&key);
                    model.retired.insert(key);
                });
            }
            3 if live.len() > 2 => {
                let first = self.pick(live.len());
                let second = (first + 1 + self.pick(live.len() - 1)) % live.len();
                let pair = [live[first].clone(), live[second].clone()];
                let model = &self.branches[&branch].model;
                if pair.iter().any(|key| model.group_of.contains_key(key)) {
                    return;
                }
                self.commit(&branch, |world, basis, model| {
                    let members: Vec<_> =
                        pair.iter().map(|key| World::authored_name(key)).collect();
                    let (intents, plan) = World::partition(vec![members]);
                    world.commit(basis, intents, plan);
                    for key in &pair {
                        model.group_of.insert(key.clone(), pair[0].clone());
                    }
                });
            }
            4 | 5 => {
                let Some(group) = self.regrouped(&branch) else {
                    return;
                };
                let leader = group[0].clone();
                let model = &self.branches[&branch].model;
                assert!(group.iter().all(|key| model.live.contains(key)));
                self.commit(&branch, |world, basis, model| {
                    let members = group.iter().map(|key| World::authored_name(key)).collect();
                    let (intents, plan) = World::partition(vec![members]);
                    world.commit(basis, intents, plan);
                    for key in group {
                        model.group_of.insert(key, leader.clone());
                    }
                });
            }
            _ if !self.held.is_empty() => {
                let choice = self.pick(self.held.len());
                let source = self.held[choice].clone();
                let fork = format!("fork.{step}");
                self.world.fork_at(&fork, &source.basis);
                let head = Held {
                    basis: self.world.branch(&fork),
                    model: source.model,
                };
                self.branches.insert(fork, head);
            }
            _ => {}
        }
    }

    /// A group's member to take out alone, or two lone ones to group together:
    /// a commit whose outcome the branch's group state decides.
    fn regrouped(&mut self, branch: &str) -> Option<Vec<String>> {
        let groups = self.branches[branch].model.group_of.clone();
        let size = |leader: &String| groups.values().filter(|of| *of == leader).count();
        let leaving = groups.iter().find(|(key, leader)| key != leader);
        let mut alone = groups.values().filter(|leader| size(leader) == 1);
        match (self.pick(2), leaving, alone.next(), alone.next()) {
            (0, Some((key, _)), ..) => Some(vec![key.clone()]),
            (1, _, Some(first), Some(second)) => Some(vec![first.clone(), second.clone()]),
            _ => None,
        }
    }

    /// Recovers the world, keeping only the bases its branch heads still are.
    fn reopen(&mut self) {
        self.world = self.world.reopened();
        let names: Vec<_> = self.branches.keys().cloned().collect();
        for name in names {
            let basis = self.head(&name);
            let held = self.branches.get_mut(&name).expect("a named branch");
            held.basis = basis;
        }
        self.held = self.branches.values().cloned().collect();
    }

    fn check(&self) {
        for (branch, held) in &self.branches {
            self.check_basis(branch, &held.basis, &held.model);
        }
    }

    fn check_basis(&self, branch: &str, basis: &AdmittedRelationalBranchBasis, model: &Model) {
        let host = SerialRequest::from_memory(
            SerialMemoryBudget::new(None),
            CancellationToken::new(),
            None,
        );
        let execution = ExecutionRequest::serial(&host);
        self.world
            .runtime
            .with_persistent_names_at_observation(&execution, &basis.observation(), |view| {
                for key in &self.keys {
                    let name = World::authored_name(key);
                    let resolved = view
                        .resolve(
                            PersistentNameKey::Entity(name),
                            &PersistentNameSelection::Exact,
                        )
                        .result;
                    let live = matches!(resolved, Ok(PersistentNameResolution::Exact(_)));
                    assert_eq!(
                        live,
                        model.live.contains(key),
                        "{branch} {key}: {resolved:?}"
                    );
                    let retired = matches!(resolved, Ok(PersistentNameResolution::Retired { .. }));
                    assert_eq!(
                        retired,
                        model.retired.contains(key),
                        "{branch} {key}: {resolved:?}"
                    );
                    let together: BTreeSet<_> = self
                        .keys
                        .iter()
                        .filter(|other| {
                            let group = view.group_of_member(GROUP_SCHEME, &name);
                            group.is_some()
                                && group
                                    == view
                                        .group_of_member(GROUP_SCHEME, &World::authored_name(other))
                        })
                        .collect();
                    let expected: BTreeSet<_> = match model.group_of.get(key) {
                        None => BTreeSet::new(),
                        Some(leader) => self
                            .keys
                            .iter()
                            .filter(|other| model.group_of.get(*other) == Some(leader))
                            .collect(),
                    };
                    assert_eq!(together, expected, "{branch} {key} grouped");
                }
            })
            .unwrap();
    }
}

#[test]
fn forks_behind_the_head_show_exactly_the_names_and_groups_copied_at_their_basis() {
    for seed in 1..=6u64 {
        let mut court = Court::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), World::new());
        for step in 0..120 {
            court.step(step);
            if step % 10 == 9 {
                court.check();
            }
        }
        let behind = court.branches.len();
        assert!(behind > 10, "seed {seed} forked {behind} branches");
        assert!(!court.branches["main"].model.live.is_empty());
    }
}

#[test]
fn forks_behind_acknowledged_checkpoints_show_exactly_the_names_and_groups_at_their_basis() {
    for seed in 1..=4u64 {
        let seed = seed.wrapping_mul(0xD1B5_4A32_D192_ED03);
        let mut court = Court::new(seed, World::durable());
        for step in 0..120 {
            court.step(step);
            if court.pick(6) == 0 {
                court.world.acknowledge_checkpoint();
            }
            if step % 10 == 9 {
                court.check();
            }
        }
        let behind = court.branches.len();
        assert!(behind > 10, "seed {seed} forked {behind} branches");

        // The same branches from the medium's pages alone, and more steps
        // behind heads observed since.
        court.world.acknowledge_checkpoint();
        court.reopen();
        court.check();
        for step in 120..160 {
            court.step(step);
        }
        court.check();
    }
}

#[test]
fn a_fork_behind_the_head_may_reuse_a_name_its_source_bore_after_the_fork_point() {
    let world = World::new();
    world.authored(&world.main(), &["shared".into()]);
    let behind = world.main();
    world.authored(&world.main(), &["later".into()]);
    world.fork_at("fork", &behind);
    world.authored(&world.branch("fork"), &["later".into()]);

    let later: PersistentNameIdentity = World::authored_name("later");
    let on_main = world.entity(&world.main(), later);
    let on_fork = world.entity(&world.branch("fork"), later);
    assert_ne!(on_main, on_fork, "each branch bore its own record");

    // Retiring one leaves the other live.
    world.retire(&world.branch("fork"), later);
    assert_eq!(world.entity(&world.main(), later), on_main);
}

#[test]
fn regroup_survives_acknowledgement_of_a_historical_fork_with_late_writes_or_children() {
    for between in ["unchanged", "commit", "child"] {
        let world = World::durable();
        world.authored(&world.main(), &["a".into(), "b".into(), "c".into()]);
        let [a, b, c] = ["a", "b", "c"].map(World::authored_name);
        world.group(&world.main(), &[a, b], 2);
        let cutoff = world.main();
        world.group(&world.main(), &[b], 1);
        world.acknowledge_checkpoint();
        world.group(&world.main(), &[a, b], 2);
        world.fork_at("historical", &cutoff);
        let captured = world.capture_checkpoint();
        let branch = match between {
            "commit" => {
                world.group(&world.branch("historical"), &[c], 1);
                "historical"
            }
            "child" => {
                world.fork_at("late-child", &world.branch("historical"));
                "late-child"
            }
            _ => "historical",
        };
        world.acknowledge_captured_checkpoint(captured);
        world.group(&world.branch(branch), &[b], 1);
        let reopened = world.reopened();
        reopened.group(&reopened.branch(branch), &[a, b], 2);
        let reopened = reopened.reopened();
        let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
        let request = ExecutionRequest::serial(&host);
        reopened
            .runtime
            .with_persistent_names_at_observation(
                &request,
                &reopened.branch(branch).observation(),
                |view| {
                    let group = view.group_of_member(GROUP_SCHEME, &a);
                    assert!(group.is_some(), "{between}");
                    assert_eq!(view.group_of_member(GROUP_SCHEME, &b), group, "{between}");
                    assert_eq!(
                        view.group_of_member(GROUP_SCHEME, &c).is_some(),
                        between == "commit"
                    );
                },
            )
            .unwrap();
    }
}
