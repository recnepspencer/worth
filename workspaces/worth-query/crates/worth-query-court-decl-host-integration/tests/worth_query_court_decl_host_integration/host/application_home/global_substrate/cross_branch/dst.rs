//! 256 deterministic schedules of forks, commits, merges, undos, promotions,
//! deletions, global deletions and cold reopens against an independent model:
//! after every step each key's count, its contributions and the reclaimed
//! keys match the model, and every reopen's full rebuild equals both the
//! incremental state and the replayed journal (`IncrementalEqualsFullRebuild`).
use std::collections::{BTreeMap, BTreeSet, HashMap};
use worth_dst::{Rng, Seed};
use worth_foundational::facade::{EntityId, PartitionId};
use worth_runtime_world::facade::{
    BranchSelection, CrossBranchHeads, HeadMove, HeadMoveDenial, ReachabilityChange,
};

type Heads = CrossBranchHeads<u32, u64, u64, u64>;
/// One branch head as the model sees it: entity slot to key.
type Rows = BTreeMap<u64, u64>;

const SEEDS: u64 = 256;
const STEPS: usize = 64;
const ENTITIES: u64 = 10;
const KEYS: u64 = 4;

struct Model {
    heads: Heads,
    live: BTreeMap<u32, (u64, Vec<u64>)>,
    retained: HashMap<u64, Rows>,
    journal: Vec<Vec<ReachabilityChange<u64>>>,
    next_head: u64,
    next_branch: u32,
}

fn entity(slot: u64) -> EntityId {
    EntityId::new(PartitionId::main(), slot, 0)
}

fn selection(rows: &Rows) -> BranchSelection<u64, u64> {
    let deltas = rows.iter().map(|(&slot, &key)| (entity(slot), key));
    BranchSelection::default()
        .plan_entity_deltas(deltas, |_, key| Some((*key, 1)))
        .unwrap()
        .next
}

impl Model {
    fn new() -> Self {
        let mut model = Self {
            heads: Heads::default(),
            live: BTreeMap::new(),
            retained: HashMap::from([(0, Rows::new())]),
            journal: Vec::new(),
            next_head: 1,
            next_branch: 1,
        };
        let root = model
            .heads
            .plan(HeadMove::Root { branch: 0, head: 0 })
            .unwrap();
        model.publish(root);
        model.live.insert(0, (0, vec![0]));
        model
    }

    fn count(&self, key: u64) -> usize {
        let rows = |head| &self.retained[head];
        self.live
            .values()
            .filter(|(head, _)| rows(head).values().any(|k| *k == key))
            .count()
    }

    fn counts(&self) -> Vec<usize> {
        (0..KEYS).map(|key| self.count(key)).collect()
    }

    fn publish(
        &mut self,
        plan: worth_runtime_world::facade::HeadMovePlan<u32, u64, u64, u64>,
    ) -> Vec<u64> {
        self.journal.push(plan.reachability().to_vec());
        self.heads.install(plan).expect("a planned move installs")
    }

    fn fresh_head(&mut self) -> u64 {
        self.next_head += 1;
        self.next_head
    }

    /// Commits `edits` on `branch`; a key pinned by a global deletion refuses.
    fn commit(
        &mut self,
        branch: u32,
        edits: Vec<(u64, Option<u64>)>,
    ) -> Result<Vec<u64>, HeadMoveDenial> {
        let head = self.fresh_head();
        let deltas: Vec<_> = edits
            .iter()
            .map(|&(slot, key)| (entity(slot), key))
            .collect();
        let plan = self
            .heads
            .plan_commit(&branch, Some(head), deltas, |_, key| {
                key.map(|key| (key, 1))
            })?;
        let (current, history) = self.live.get_mut(&branch).unwrap();
        let mut rows = self.retained[current].clone();
        for (slot, key) in edits {
            match key {
                Some(key) => rows.insert(slot, key),
                None => rows.remove(&slot),
            };
        }
        *current = head;
        history.push(head);
        self.retained.insert(head, rows);
        Ok(self.publish(plan))
    }

    fn step(&mut self, rng: &mut Rng) {
        let before = self.counts();
        let branches: Vec<u32> = self.live.keys().copied().collect();
        let branch = rng.pick(&branches);
        let reclaimed = match rng.below(8) {
            0 if self.live.len() < 6 => {
                let history = &self.live[&branch].1;
                let inherits = history[rng.below(history.len())];
                let child = self.next_branch;
                self.next_branch += 1;
                let head = self.fresh_head();
                let fork = HeadMove::Fork {
                    parent: branch,
                    branch: child,
                    inherits,
                    head,
                };
                let plan = self.heads.plan(fork).expect("a retained head forks");
                let reclaimed = self.publish(plan);
                self.retained.insert(head, self.retained[&inherits].clone());
                self.live.insert(child, (head, vec![head]));
                reclaimed
            }
            0 | 1 | 2 => {
                let edits = (0..1 + rng.below(3))
                    .map(|_| {
                        let slot = rng.below(ENTITIES as usize) as u64;
                        let key = (rng.below(KEYS as usize + 1) as u64).checked_sub(1);
                        (slot, key)
                    })
                    .collect::<BTreeMap<_, _>>()
                    .into_iter()
                    .collect();
                self.commit(branch, edits).expect("no key is pinned")
            }
            3 | 4 => {
                // A merge or a promotion lands the source's rows on the target;
                // a promotion then retires its source.
                let source = rng.pick(&branches);
                let rows = self.retained[&self.live[&source].0].clone();
                let target = self.retained[&self.live[&branch].0].clone();
                let edits = (0..ENTITIES)
                    .filter(|slot| rows.get(slot) != target.get(slot))
                    .map(|slot| (slot, rows.get(&slot).copied()))
                    .collect();
                let mut reclaimed = self.commit(branch, edits).expect("no key is pinned");
                if source != branch && rng.below(2) == 0 {
                    let retire = self
                        .heads
                        .plan(HeadMove::Retire { branch: source })
                        .unwrap();
                    reclaimed.extend(self.publish(retire));
                    self.live.remove(&source);
                }
                reclaimed
            }
            5 => {
                let (current, history) = &self.live[&branch];
                let target = history[rng.below(history.len())];
                let current = *current;
                let plan = self
                    .heads
                    .plan(HeadMove::Select {
                        branch,
                        head: target,
                    })
                    .unwrap();
                let reclaimed = self.publish(plan);
                let entry = self.live.get_mut(&branch).unwrap();
                entry.0 = target;
                assert!(current == target || entry.1.contains(&target));
                reclaimed
            }
            6 if self.live.len() > 1 => {
                let plan = self.heads.plan(HeadMove::Retire { branch }).unwrap();
                let reclaimed = self.publish(plan);
                self.live.remove(&branch);
                reclaimed
            }
            6 => Vec::new(),
            _ => {
                self.global_delete(rng, branch);
                Vec::new()
            }
        };
        self.check(&before, reclaimed);
    }

    /// A global deletion pins its key only while no live branch references
    /// it; while pinned, a commit referencing the key refuses.
    fn global_delete(&mut self, rng: &mut Rng, branch: u32) {
        let key = rng.below(KEYS as usize) as u64;
        let pinned = self.heads.pin_unreferenced(key);
        match NonZeroCount::of(self.count(key)) {
            Some(count) => assert_eq!(pinned.unwrap_err().still_referenced_by(), Some(count.0)),
            None => {
                pinned.expect("an unreferenced key pins");
                let refused = self.commit(branch, vec![(ENTITIES, Some(key))]);
                assert_eq!(refused.unwrap_err(), HeadMoveDenial::KeyPinned);
                self.heads.unpin(&key);
            }
        }
    }

    fn check(&self, before: &[usize], reclaimed: Vec<u64>) {
        let after = self.counts();
        for key in 0..KEYS {
            assert_eq!(
                self.heads.reachability().referenced_by(&key),
                after[key as usize]
            );
            let mut actual: Vec<u32> = self
                .heads
                .contributions(&key)
                .into_iter()
                .map(|(b, _)| b)
                .collect();
            let mut expected: Vec<u32> = self
                .live
                .iter()
                .flat_map(|(b, (head, _))| {
                    self.retained[head]
                        .values()
                        .filter(|k| **k == key)
                        .map(move |_| *b)
                })
                .collect();
            actual.sort_unstable();
            expected.sort_unstable();
            assert_eq!(actual, expected, "key {key} contributions");
        }
        let expected: BTreeSet<u64> = (0..KEYS)
            .filter(|&key| before[key as usize] > 0 && after[key as usize] == 0)
            .collect();
        assert_eq!(reclaimed.into_iter().collect::<BTreeSet<_>>(), expected);
    }

    /// Cold reopen: rebuild from every live head, compare it with the
    /// incremental state and the journal, then continue from the rebuild.
    fn reopen(&mut self) {
        let heads = self
            .live
            .iter()
            .map(|(&b, &(head, _))| (b, head, selection(&self.retained[&head])));
        let rebuilt = Heads::rebuild(heads).unwrap();
        assert!(rebuilt
            .reachability()
            .agrees_with_rebuild(self.heads.reachability()));
        let mut journaled = HashMap::new();
        for change in self.journal.iter().flatten() {
            journaled.insert(change.head, change.after);
        }
        for (head, count) in journaled {
            assert_eq!(
                rebuilt.reachability().branches_selecting(&head),
                count,
                "head {head}"
            );
        }
        self.heads = rebuilt;
        for (head, history) in self.live.values_mut() {
            *history = vec![*head];
        }
    }
}

struct NonZeroCount(std::num::NonZeroUsize);

impl NonZeroCount {
    fn of(count: usize) -> Option<Self> {
        std::num::NonZeroUsize::new(count).map(Self)
    }
}

#[test]
fn incremental_reachability_equals_full_rebuild_on_every_reopen_for_256_seeds() {
    for seed in 0..SEEDS {
        let mut rng = Seed::new(seed).rng();
        let mut model = Model::new();
        for step in 0..STEPS {
            if rng.below(10) == 0 {
                model.reopen();
            }
            let outcome =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| model.step(&mut rng)));
            if let Err(panic) = outcome {
                eprintln!("seed {seed} step {step} violated an invariant");
                std::panic::resume_unwind(panic);
            }
        }
        model.reopen();
    }
}
