//! Assemblies of several suppliers under random edits, grants, forks,
//! merges, pins and reopens, within budget. After every step each reader's
//! placed members, close pairs and gaps equal those of a fresh home holding
//! only what the simulator's own model of the grants says it may see.
//!
//! In that home the reader may read everything, so no permission check
//! shapes the expected answer. A supplier's recipe the reader may not see,
//! but whose weight a visible member released to it, is there as a stand-in
//! with the same weight and other steps ([`model::Assembly::seen_by`]).

mod model;
mod program;
mod world;

use dst_court::{Matrix, Rng, Trace};
use worth_query_host::PinnedSnapshot;

use super::matrix_run::run_matrix;
use model::{Assembly, Member, Op, Reader, CONTAINERS, READERS, SCOPES};
use program::Works;
use world::{Prices, Told, World};

pub const MATRIX: Matrix = Matrix::new("witnessed_rows_dst", 24, 50);

/// What the matrix must have exercised for its silence to mean something.
#[derive(Debug, Default)]
struct Tally {
    pairs: usize,
    gaps: usize,
    hidden: usize,
    stand_ins: usize,
    merges: usize,
    reopens: usize,
    held: usize,
}

#[test]
fn witnessed_rows_dst() {
    let tally = std::cell::RefCell::new(Tally::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        Simulation::new(seed).run(steps, trace, &mut tally.borrow_mut());
    });
    let tally = tally.into_inner();
    eprintln!("{tally:?}");
    let Tally {
        pairs,
        gaps,
        hidden,
        stand_ins,
        merges,
        reopens,
        held,
    } = tally;
    // One replayed seed need not meet every scenario.
    if std::env::var_os("WORTH_DST_SEED").is_none() {
        let met = [pairs, gaps, hidden, stand_ins, merges, reopens, held];
        assert!(met.iter().all(|times| *times > 0), "{met:?}");
    }
}

/// The feature line, and what both lines held when it left main.
struct Fork {
    base: Assembly,
    line: Assembly,
}

struct Simulation {
    rng: Rng,
    world: World,
    main: Assembly,
    fork: Option<Fork>,
    readers: [Reader; READERS],
    /// A snapshot, whose it is and what it told.
    held: Option<(usize, PinnedSnapshot<Works>, Told)>,
}

impl Simulation {
    fn new(seed: u64) -> Self {
        let main = Assembly::default();
        Self {
            rng: Rng::new(seed),
            world: World::create(&main),
            main,
            fork: None,
            readers: Reader::all(),
            held: None,
        }
    }

    fn run(mut self, steps: usize, trace: &mut Trace, tally: &mut Tally) {
        self.world.grant_all(&self.readers);
        for step in 0..steps {
            let op = self.draw();
            trace.op(step, format_args!("{op:?}"));
            self.apply(&op, tally);
            self.compare(tally);
        }
    }

    fn draw(&mut self) -> Op {
        let rng = &mut self.rng;
        let member = rng.index(self.main.next.max(1));
        let feature = self.fork.is_some() && rng.chance(1, 2);
        let scope = rng.index(SCOPES);
        // Mostly inward, so that few assemblies contain themselves.
        let container = rng.index(CONTAINERS);
        let recipe = rng.index(self.main.recipes.len());
        // Below zero nothing below the member can be placed.
        let offset = i64::try_from(rng.below(9)).expect("a small number") - 1;
        let cost = i64::try_from(rng.below(6)).expect("a small number") - 1;
        let edit = match rng.weighted(&[9, 6, 2, 3, 2, 5, 4, 3, 2]) {
            0 => model::Edit::Insert(Member {
                container,
                scope,
                offset,
                cost,
                inner: None,
                recipe: None,
            }),
            1 => model::Edit::Offset(member, offset),
            2 => model::Edit::Cost(member, cost),
            3 => model::Edit::Move(member, scope),
            4 => model::Edit::Delete(member),
            5 => model::Edit::Nest(member, rng.chance(3, 4).then_some(container)),
            6 => model::Edit::Supply(member, rng.chance(3, 4).then_some(recipe)),
            7 => model::Edit::Weight(recipe, offset),
            _ => model::Edit::Steps(recipe, offset + 100),
        };
        match rng.weighted(&[16, 3, 1, 1, 1, 2]) {
            0 => Op::Edit { feature, edit },
            1 => Op::Grant {
                reader: rng.index(READERS),
                scope,
                on: rng.chance(2, 3),
            },
            2 => Op::Fork,
            3 => Op::Merge,
            4 => Op::Reopen,
            _ => Op::Hold(rng.index(READERS)),
        }
    }

    fn apply(&mut self, op: &Op, tally: &mut Tally) {
        match op {
            Op::Edit { feature, edit } => self.edit(*feature, edit),
            Op::Grant { reader, scope, on } => {
                self.held = None;
                self.readers[*reader].scopes[*scope] = *on;
                self.world.regrant(*reader, *scope, *on);
            }
            Op::Fork if self.fork.is_none() => {
                self.world.fork();
                self.fork = Some(Fork {
                    base: self.main.clone(),
                    line: self.main.clone(),
                });
            }
            Op::Merge => {
                if let Some(Fork { base, line }) = self.fork.take() {
                    self.world.merge();
                    self.main.take(&base, line);
                    tally.merges += 1;
                }
            }
            Op::Reopen => {
                self.held = None;
                self.world = std::mem::take(&mut self.world).reopen();
                tally.reopens += 1;
            }
            Op::Hold(reader) => {
                let pin = self.world.pin(*reader, false);
                let told = self.world.tell(&pin, self.prices(*reader));
                self.held = Some((*reader, pin, told));
            }
            Op::Fork => {}
        }
    }

    /// Applies `edit` to one line, unless the other changed the same row.
    fn edit(&mut self, feature: bool, edit: &model::Edit) {
        if let Some(Fork { base, line }) = &self.fork {
            let other = if feature { &self.main } else { line };
            if edit.moves() || !other.agrees(base, edit) {
                return;
            }
        }
        let next = self.main.next;
        let line = match &mut self.fork {
            Some(fork) if feature => &mut fork.line,
            _ => &mut self.main,
        };
        line.next = next;
        if !line.apply(edit) {
            return;
        }
        let next = line.next;
        self.main.next = next;
        if edit.moves() {
            // A held answer is judged where its witnesses stand now.
            self.held = None;
        }
        let ran = self.world.runs();
        self.world.edit(feature, edit, next);
        if matches!(edit, model::Edit::Steps(..)) {
            assert_eq!(self.world.runs(), ran, "an unreleased step ran a callback");
        }
    }

    fn prices(&self, reader: usize) -> Prices {
        match self.readers[reader].priced {
            true => Prices::Shown,
            false => Prices::Withheld,
        }
    }

    fn compare(&self, tally: &mut Tally) {
        let ran = self.world.runs();
        if let Some((reader, pin, told)) = &self.held {
            let again = self.world.tell(pin, self.prices(*reader));
            assert_eq!(&again, told, "a held snapshot of reader {reader} changed");
            tally.held += 1;
        }
        let lines = [Some(&self.main), self.fork.as_ref().map(|fork| &fork.line)];
        for (line, feature) in lines.into_iter().zip([false, true]) {
            let Some(line) = line else { continue };
            for (at, reader) in self.readers.iter().enumerate() {
                let (inputs, stand_ins) = line.seen_by(reader);
                let fresh = World::create(&inputs);
                let prices = match reader.priced {
                    true => Prices::Shown,
                    false => Prices::Ignored,
                };
                let expected = fresh.tell(&fresh.author_pin(), prices);
                let told = self
                    .world
                    .tell(&self.world.pin(at, feature), self.prices(at));
                assert_eq!(
                    told, expected,
                    "reader {at} {reader:?} on feature {feature} of {line:?}"
                );
                tally.pairs += told.pairs();
                tally.gaps += told.gaps();
                tally.stand_ins += stand_ins;
                tally.hidden += line.members.len() - inputs.members.len();
            }
        }
        assert_eq!(self.world.runs(), ran, "a read ran a callback");
    }
}
