//! Random drafts over a few shelves and fewer keys, so that unrelated
//! parcels often leave under one key. A draft lands with the names and
//! lineages it had, however many commits it took.
use super::differential::Dice;
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use worth_query_host::SnapshotRead;

const SHELVES: usize = 3;
const KEYS: [&str; 5] = ["p", "q", "r", "t", "u"];

type Slot = (usize, &'static str);
/// Where the name of each parcel comes from.
type Plan = BTreeMap<Slot, String>;

struct Planner {
    dice: Dice,
    births: usize,
    /// What the draft began with.
    main: Plan,
    now: Plan,
}

impl Planner {
    fn take(&mut self, next: &mut Plan, pool: &mut Vec<Slot>) -> &'static str {
        let slot = pool.swap_remove(self.dice.roll(pool.len()));
        next.remove(&slot);
        slot.1
    }

    /// Puts a parcel on a free slot, if a few rolls find one. A slot that
    /// main holds would land as main's parcel.
    fn put(&mut self, next: &mut Plan, origin: String) {
        for _ in 0..8 {
            let slot = (self.dice.roll(SHELVES), KEYS[self.dice.roll(KEYS.len())]);
            if [&self.main, &self.now, next]
                .iter()
                .all(|p| !p.contains_key(&slot))
            {
                next.insert(slot, origin);
                return;
            }
        }
    }

    /// Restores a birth whose parcel has left, most often one main still holds.
    fn again(&mut self, next: &mut Plan) {
        let left = |origin: &String| !self.now.values().any(|held| held == origin);
        let held = self.main.values().filter(|o| o.starts_with('=') && left(o));
        let mut origins: Vec<_> = held.cloned().collect();
        if origins.is_empty() {
            origins.extend((0..self.births).map(|b| format!("=b{b}")).filter(left));
        }
        if !origins.is_empty() {
            let origin = origins.swap_remove(self.dice.roll(origins.len()));
            self.put(next, origin);
        }
    }

    fn step(&mut self) -> Plan {
        let mut next = self.now.clone();
        let mut pool: Vec<_> = self.now.keys().copied().collect();
        for _ in 0..1 + self.dice.roll(3) {
            match self.dice.roll(12) {
                0..=2 if !pool.is_empty() => {
                    let parent = self.take(&mut next, &mut pool);
                    for side in 0..2 + self.dice.roll(2) {
                        self.put(&mut next, format!("<{parent}#{side}"));
                    }
                }
                3 | 4 if pool.len() > 1 => {
                    let parents = [(); 2].map(|()| self.take(&mut next, &mut pool));
                    self.put(&mut next, format!("<{}", parents.join("+")));
                }
                5 if !pool.is_empty() => {
                    self.take(&mut next, &mut pool);
                }
                8 if pool.len() > 1 => {
                    let parents = [(); 2].map(|()| self.take(&mut next, &mut pool));
                    self.put(&mut next, format!("<<{}", parents.join("+")));
                }
                9 | 10 if pool.len() > 1 => {
                    let absorbed = self.take(&mut next, &mut pool);
                    let keeper = pool.swap_remove(self.dice.roll(pool.len()));
                    next.insert(keeper, format!("<<{}+{absorbed}", keeper.1));
                }
                11 if !pool.is_empty() => {
                    let slot = pool.swap_remove(self.dice.roll(pool.len()));
                    next.insert(slot, String::new());
                }
                6 if self.births > 0 => self.again(&mut next),
                _ => {
                    self.put(&mut next, format!("=b{}", self.births));
                    self.births += 1;
                }
            }
        }
        next
    }

    /// Commits `count` random steps to `w` and answers the plans that landed.
    /// A step the world refuses, such as one with an ambiguous key, is no step.
    fn advance(&mut self, w: &World, count: usize) -> Vec<[String; SHELVES]> {
        let mut landed = Vec::new();
        for _ in 0..count {
            let next = self.step();
            let texts = std::array::from_fn(|shelf| {
                let held = next.iter().filter(|((at, _), _)| *at == shelf);
                held.map(|((_, key), origin)| format!("{key}{origin} "))
                    .collect()
            });
            if w.plan(&plans(&texts)).is_ok() {
                self.now = next;
                landed.push(texts);
            }
        }
        landed
    }
}

fn plans(texts: &[String; SHELVES]) -> Vec<(usize, &str)> {
    texts.iter().map(String::as_str).enumerate().collect()
}

/// Which of the first `births` parcels could be born on an empty shelf now,
/// and which of `names` that birth leads back to.
fn reborn(w: &World, births: usize, names: &BTreeSet<EntityName>) -> Vec<Option<Vec<bool>>> {
    let again = (0..births).map(|birth| {
        let gesture = w.s.begin_gesture().unwrap();
        let plan = format!("z=b{birth}");
        w.redraft(&gesture, &[], &[(SHELVES, &plan)]).ok()?;
        let pin = gesture.pin().unwrap();
        let id = named(&pin)[&format!("{SHELVES}/z")];
        let held = pin.resolve_name(id, NameSelection::AllDescendants).unwrap();
        let leads = names.iter().map(|&name| {
            let found = pin.resolve_name(name, NameSelection::AllDescendants);
            found.unwrap() == held
        });
        Some(leads.collect())
    });
    again.collect()
}

#[test]
fn a_draft_lands_with_the_names_and_lineages_it_had() {
    for seed in 0..48 {
        let mut planner = Planner {
            dice: Dice(seed),
            births: 0,
            main: Plan::new(),
            now: Plan::new(),
        };
        let w = setup(&RamDisk::new(), &[""; SHELVES + 1]);
        let before = planner.advance(&w, 6);
        planner.main = planner.now.clone();
        let names: BTreeSet<_> = w.names().into_values().collect();
        let draft = w.fork();
        let steps = planner.advance(&w, 4);
        let drafted = w.names();
        let ends = |w: &World| names.iter().map(|&n| w.now(n)).collect::<Vec<_>>();
        let lineage = ends(&w);
        let back = reborn(&w, planner.births, &names);
        w.s.branches().switch(MAIN).unwrap();
        w.diverge();
        w.land(draft);
        assert_eq!(w.names(), drafted, "{seed}");
        assert_eq!(ends(&w), lineage, "{seed}");
        assert_eq!(reborn(&w, planner.births, &names), back, "{seed}");

        let w = setup(&RamDisk::new(), &[""; SHELVES + 1]);
        for texts in &before {
            w.plan(&plans(texts)).unwrap();
        }
        let gesture = w.s.begin_gesture().unwrap();
        for texts in &steps {
            w.redraft(&gesture, &[], &plans(texts)).unwrap();
        }
        gesture.adopt(None).unwrap();
        assert_eq!(w.names(), drafted, "{seed}");
        assert_eq!(ends(&w), lineage, "{seed}");
        assert_eq!(reborn(&w, planner.births, &names), back, "{seed}");
    }
}
