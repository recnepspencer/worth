//! Random histories over several shelves must read exactly like the same
//! history kept on one shelf, where every parent is the subject's own.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use worth_query_host::HistoryStep;

const SHELVES: usize = 4;

pub(super) struct Dice(pub(super) u64);

impl Dice {
    /// SplitMix64, reduced to `0..sides`.
    pub(super) fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ (x >> 31)) % sides as u64) as usize
    }
}

/// What one commit holds.
#[derive(Clone, Default)]
struct State {
    shelves: Vec<EntityRef<Shelf>>,
    /// The shelf and origin of each parcel, by key. No key is reused.
    live: BTreeMap<String, (usize, String)>,
    /// Every key so far, with the keys that continue it.
    successors: BTreeMap<String, Vec<String>>,
}

impl State {
    fn put(&mut self, key: &str, shelf: usize, origin: String) {
        self.live.insert(key.to_owned(), (shelf, origin));
        self.successors.entry(key.to_owned()).or_default();
    }

    fn consume(&mut self, key: &str, into: &[String]) {
        self.live.remove(key);
        self.successors.insert(key.to_owned(), into.to_vec());
    }

    /// The plan of one shelf, or of one that holds every parcel.
    fn plan(&self, shelf: Option<usize>) -> String {
        let mut plan = String::new();
        for (key, (at, origin)) in &self.live {
            if shelf.is_none_or(|shelf| shelf == *at) {
                plan.extend([key, origin, " "]);
            }
        }
        plan
    }

    fn ends(&self, key: &str) -> BTreeSet<String> {
        if self.live.contains_key(key) {
            return BTreeSet::from([key.to_owned()]);
        }
        let next = self.successors[key].iter();
        next.flat_map(|key| self.ends(key)).collect()
    }

    /// Births that retired without a successor.
    fn retired(&self) -> Vec<String> {
        let ended = self.successors.iter().filter(|(key, next)| {
            key.starts_with('b') && next.is_empty() && !self.live.contains_key(*key)
        });
        ended.map(|(key, _)| key.clone()).collect()
    }
}

/// The same history sharded over `many` shelves and kept on `one`.
struct Twins {
    many: World,
    one: World,
    dice: Dice,
    made: usize,
    commits: u64,
    states: Vec<State>,
    at: usize,
    names: BTreeMap<String, [EntityName; 2]>,
}

impl Twins {
    fn new(disk: &RamDisk, seed: u64) -> Self {
        let many = setup(disk, &[""; SHELVES]);
        many.runs.lock().unwrap().clear();
        let state = State {
            shelves: many.shelves.clone(),
            ..State::default()
        };
        Self {
            many,
            one: setup(&RamDisk::new(), &[""]),
            dice: Dice(seed),
            made: 0,
            commits: 0,
            states: vec![state],
            at: 0,
            names: BTreeMap::new(),
        }
    }

    fn key(&mut self, kind: char) -> String {
        self.made += 1;
        format!("{kind}{}", self.made)
    }

    /// Takes one parcel out of `pool`, so that a commit uses it once.
    fn take(&mut self, pool: &mut Vec<String>) -> String {
        let index = self.dice.roll(pool.len());
        pool.swap_remove(index)
    }

    fn merge(&mut self, next: &mut State, parents: &[String], shelf: usize) {
        let merged = self.key('m');
        for parent in parents {
            next.consume(parent, std::slice::from_ref(&merged));
        }
        next.put(&merged, shelf, format!("<{}", parents.join("+")));
    }

    /// Changes `next` once. `pool` holds the parcels of the commit before.
    fn edit(&mut self, next: &mut State, pool: &mut Vec<String>) {
        let shelf = self.dice.roll(SHELVES);
        match self.dice.roll(12) {
            0..=2 if !pool.is_empty() => {
                let parent = self.take(pool);
                let mut parts = Vec::new();
                for _ in 0..2 + self.dice.roll(2) {
                    let part = self.key('s');
                    let origin = format!("<{parent}#{}", self.made);
                    next.put(&part, self.dice.roll(SHELVES), origin);
                    parts.push(part);
                }
                next.consume(&parent, &parts);
            }
            3 | 4 if pool.len() > 1 => {
                let count = 2 + self.dice.roll(2.min(pool.len() - 1));
                let parents: Vec<_> = (0..count).map(|_| self.take(pool)).collect();
                self.merge(next, &parents, shelf);
            }
            9 if pool.len() > 1 => {
                let parents = [self.take(pool), self.take(pool)];
                let moved = self.key('k');
                for parent in &parents {
                    next.consume(parent, std::slice::from_ref(&moved));
                }
                next.put(&moved, shelf, format!("<<{}", parents.join("+")));
            }
            10 | 11 if pool.len() > 1 => {
                let (keeper, gone) = (self.take(pool), self.take(pool));
                next.consume(&gone, std::slice::from_ref(&keeper));
                let (_, origin) = next.live.get_mut(&keeper).unwrap();
                *origin = format!("<<{keeper}+{gone}");
            }
            5 if !pool.is_empty() => {
                let gone = self.take(pool);
                next.live.remove(&gone);
            }
            6 if !next.retired().is_empty() => {
                let mut retired = next.retired();
                let back = self.take(&mut retired);
                next.put(&back, shelf, format!("={back}"));
            }
            7 if pool.iter().any(|key| key.starts_with('b')) => {
                let (mut births, rest) = pool.drain(..).partition(|key| key.starts_with('b'));
                *pool = rest;
                let moved = self.take(&mut births);
                pool.append(&mut births);
                next.put(&moved, shelf, format!("={moved}"));
            }
            _ => {
                let born = self.key('b');
                next.put(&born, shelf, format!("={born}"));
            }
        }
    }

    /// Writes `next` to both worlds. An empty shelf replaces the one `gone`.
    fn write(&mut self, next: &mut State, gone: Option<usize>, abandon: bool) {
        let now = &self.states[self.at];
        self.commits += 1;
        let mut many = Vec::new();
        for shelf in (0..SHELVES).filter(|shelf| Some(*shelf) != gone) {
            let plan = next.plan(Some(shelf));
            if plan != now.plan(Some(shelf)) {
                many.push((now.shelves[shelf], plan));
            }
        }
        let one = vec![(self.one.shelves[0], next.plan(None))];
        let (at, gone) = (gone, gone.map(|shelf| now.shelves[shelf]));
        for (w, plans, gone) in [(&self.many, many, gone), (&self.one, one, None)] {
            let mut ops = vec![ArrangeOp::SetWarehouseRevision {
                warehouse: w.warehouse,
                revision: self.commits,
            }];
            for (shelf, plan) in &plans {
                ops.push(ArrangeOp::SetShelfParcels {
                    shelf: *shelf,
                    parcels: text(plan),
                });
            }
            if abandon {
                ops.push(ArrangeOp::AbortWithNotFound {
                    id: w.warehouse.id(),
                });
            } else if let Some(shelf) = gone {
                ops.push(ArrangeOp::DeleteShelf { shelf });
                ops.push(ArrangeOp::InsertShelf {
                    warehouse: w.warehouse,
                    number: SHELVES as u64,
                    parcels: text(""),
                    crates: text(""),
                });
            }
            let done = w.s.act(Arrange {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            });
            assert_eq!(done.is_err(), abandon, "{done:?} {plans:?}");
            if let (Ok(out), Some(gone)) = (done, at)
                && let Some(&new) = out.shelves.first()
            {
                next.shelves[gone] = new;
            }
        }
    }

    fn landed(&mut self, next: State) {
        self.states.truncate(self.at + 1);
        self.states.push(next);
        self.step_to(self.at + 1);
    }

    /// Checks that only shelves which differ between the states ran.
    fn step_to(&mut self, at: usize) {
        let (from, to) = (&self.states[self.at], &self.states[at]);
        for shelf in 0..SHELVES {
            if from.shelves[shelf] == to.shelves[shelf]
                && from.plan(Some(shelf)) == to.plan(Some(shelf))
            {
                let runs = self.many.runs.lock().unwrap();
                assert_eq!(runs.get(&to.shelves[shelf].id()), None);
            }
        }
        self.at = at;
        self.many.runs.lock().unwrap().clear();
        self.check();
    }

    /// Replaces a shelf by an empty one. Its parcels retire or merge elsewhere.
    fn replace_shelf(&mut self) {
        let mut next = self.states[self.at].clone();
        let gone = self.dice.roll(SHELVES);
        let held = next.live.iter().filter(|(_, (shelf, _))| *shelf == gone);
        let held: Vec<_> = held.map(|(key, _)| key.clone()).collect();
        if held.len() > 1 && self.dice.roll(3) > 0 {
            self.merge(&mut next, &held, (gone + 1) % SHELVES);
        } else {
            next.live.retain(|key, _| !held.contains(key));
        }
        self.write(&mut next, Some(gone), false);
        self.landed(next);
    }

    fn step(&mut self) {
        match self.dice.roll(12) {
            0 | 1 if self.at > 0 => {
                for w in [&self.many, &self.one] {
                    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
                }
                self.step_to(self.at - 1);
            }
            2 if self.at + 1 < self.states.len() => {
                for w in [&self.many, &self.one] {
                    // The head may also start an older, abandoned line.
                    let line = w.s.current_branch().unwrap();
                    let head = w.s.branch_head().unwrap();
                    let offer =
                        w.s.history()
                            .futures(&head)
                            .unwrap()
                            .into_iter()
                            .find(|o| o.line() == line)
                            .unwrap();
                    let step = w.s.history().redo_to(&offer);
                    assert!(
                        matches!(step, Ok(HistoryStep::Moved { selected: true, .. })),
                        "{step:?}"
                    );
                }
                self.step_to(self.at + 1);
            }
            3 => self.replace_shelf(),
            choice => {
                let mut next = self.states[self.at].clone();
                let mut pool: Vec<_> = next.live.keys().cloned().collect();
                for _ in 0..1 + self.dice.roll(3) {
                    self.edit(&mut next, &mut pool);
                }
                let abandon = choice == 4;
                self.write(&mut next, None, abandon);
                if abandon {
                    self.many.runs.lock().unwrap().clear();
                    self.check();
                } else {
                    self.landed(next);
                }
            }
        }
    }

    fn check(&mut self) {
        let state = &self.states[self.at];
        let sessions = [&self.many.s, &self.one.s];
        let seen = sessions.map(named);
        for key in state.live.keys() {
            let held = [seen[0][key], seen[1][key]];
            let names = *self.names.entry(key.clone()).or_insert(held);
            assert_eq!(names, held, "{key} changed its name");
        }
        for (world, s) in sessions.into_iter().enumerate() {
            assert!(seen[world].keys().eq(state.live.keys()));
            let names = self.names.iter().map(|(key, names)| (key, names[world]));
            check_names(s, state, names);
        }
    }
}

/// The name of every live parcel, by key.
fn named(s: &Session<Storage>) -> BTreeMap<String, EntityName> {
    let pin = s.pin().unwrap();
    let name = |(id, place): (EntityId, String)| {
        let (_, key) = place.split_once('/').unwrap();
        (key.to_owned(), pin.name_of(id).unwrap().unwrap())
    };
    parcels(s).into_iter().map(name).collect()
}

/// Every name leads to the live parcels that continue it in `state`. One
/// from an undone commit is unknown, unless the same parcels merged again.
fn check_names<'a>(
    s: &Session<Storage>,
    state: &State,
    names: impl Iterator<Item = (&'a String, EntityName)>,
) {
    let names: Vec<_> = names.collect();
    for &(key, name) in &names {
        let found = resolved(s, name).ok().map(|places| {
            let keys = places.iter().map(|p| p.split_once('/').unwrap().1);
            keys.map(str::to_owned).collect::<BTreeSet<_>>()
        });
        let mut known = names.iter().filter(|(_, other)| *other == name);
        let known = known.find(|(key, _)| state.successors.contains_key(*key));
        let expected = known.map(|(key, _)| state.ends(key));
        assert_eq!(found, expected, "{key}");
    }
}

#[test]
fn sharded_histories_resolve_like_the_same_history_on_one_shelf() {
    for seed in 0..8 {
        let disk = RamDisk::new();
        let mut twins = Twins::new(&disk, seed);
        for _ in 0..40 {
            twins.step();
        }
        let Twins {
            many,
            states,
            at,
            names,
            ..
        } = twins;
        let who = many.s.principal();
        drop(many);
        disk.crash();
        let (home, _) = open_storage(&disk);
        let s = home.session(who).unwrap();
        let names = names.iter().map(|(key, names)| (key, names[0]));
        check_names(&s, &states[at], names);
    }
}
