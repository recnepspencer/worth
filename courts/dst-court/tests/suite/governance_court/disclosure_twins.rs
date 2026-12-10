//! C6, twin-world disclosure non-interference on diff, preview and live
//! surfaces: two homes run the same public history, a public reader with
//! enter on both branches (and merge on main, which discloses no row)
//! reading only the open scope; the second twin's batches also write
//! sealed rows, edit the open rows' sensitive cost, and once land more
//! than 4096 sealed rows in one commit. The reader's transcript
//! ([`transcript`]) is byte-identical across the twins after every step.

mod transcript;

use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, BranchId, EntityId, GrantTarget, Home, RamDisk, Session, Write, MAIN,
};

use super::super::governed_home::{
    self, administer, administrator, allow, Gov, Item, SetClock, LIFECYCLE, OPEN, SEALED, START,
};
use super::super::matrix_run::run_matrix;
use transcript::Reader;

pub const MATRIX: Matrix = Matrix::new("hidden_writes_never_move_the_public_transcript", 8, 20);
/// More sealed rows than a disclosed diff's row cap.
const LARGE: usize = 4_200;

#[test]
fn hidden_writes_never_move_the_public_transcript() {
    run_matrix(&MATRIX, twins);
}

/// One twin: its home, the reader's open surfaces, the rows written so
/// far on each branch.
struct Twin {
    home: Home<Gov>,
    admin: EntityId,
    feature: BranchId,
    reader: Reader,
    /// Public rows, with the branch each lives on.
    public: Vec<(EntityRef<Item>, BranchId)>,
    sealed: Vec<(EntityRef<Item>, BranchId)>,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Insert {
        feature: bool,
        amount: i64,
        hidden: usize,
    },
    Edit {
        item: usize,
        amount: i64,
    },
}

fn twins(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let mut twins = [Twin::create(), Twin::create()];
    let large_at = rng.index(steps.max(1));
    for step in 0..steps {
        let insert = step == 0 || step == large_at || rng.chance(1, 2);
        let drawn = match insert {
            // The large commit lands on main, where the stream, the live
            // aggregate and the memo follow it.
            true => Step::Insert {
                feature: step != large_at && rng.chance(1, 2),
                amount: rng.range(1, 999) as i64,
                hidden: if step == large_at {
                    LARGE
                } else {
                    rng.range(0, 6) as usize
                },
            },
            false => Step::Edit {
                item: rng.index(64),
                amount: rng.range(1, 999) as i64,
            },
        };
        trace.op(step, format!("{drawn:?}"));
        for (twin, world) in twins.iter_mut().enumerate() {
            world.apply(drawn, twin == 1, step);
        }
        let [plain, hiding] = &mut twins;
        let (plain, hiding) = (plain.observe(), hiding.observe());
        for (line, (a, b)) in plain.iter().zip(&hiding).enumerate() {
            assert_eq!(
                a, b,
                "twin non-interference: transcript line {line} differs"
            );
        }
        trace.note(plain.join(" | "));
    }
}

impl Twin {
    fn create() -> Self {
        let clock = Arc::new(SetClock::at(START));
        let home = governed_home::open(&RamDisk::new(), &clock);
        let admin = administrator(&home, MAIN);
        let reader = governed_home::register(&home, "reader");
        allow(
            &home,
            "reader open",
            reader,
            &[Ability::Read],
            GrantTarget::Scope(OPEN),
        );
        allow(
            &home,
            "reader main",
            reader,
            LIFECYCLE,
            GrantTarget::Branch(MAIN),
        );
        let author = home.session(admin).expect("a session opens");
        let feature = author.branches().create("feature").expect("forks");
        administer(&home, admin, feature);
        allow(
            &home,
            "reader feature",
            reader,
            &[Ability::Enter],
            GrantTarget::Branch(feature),
        );
        let reader = Reader::open(&home, reader);
        Self {
            home,
            admin,
            feature,
            reader,
            public: Vec::new(),
            sealed: Vec::new(),
        }
    }

    fn on(&self, branch: BranchId) -> Session<Gov> {
        let session = self.home.session(self.admin).expect("a session opens");
        session.branches().switch(branch).expect("switches");
        session
    }

    /// Runs `step` in one batch: its public write first, then (in the
    /// hiding twin) the hidden writes, so both twins mint the same public
    /// ids.
    fn apply(&mut self, step: Step, hiding: bool, at: usize) {
        match step {
            Step::Insert {
                feature,
                amount,
                hidden,
            } => {
                let branch = if feature { self.feature } else { MAIN };
                let hidden = if hiding { hidden } else { 0 };
                let ((item, sealed), _) = (self.on(branch).batch().expect("a batch"))
                    .run(|w| {
                        let item = w.in_scope(OPEN).insert(Item { amount, cost: 1 })?;
                        let sealed = (0..hidden)
                            .map(|n| {
                                w.in_scope(SEALED).insert(Item {
                                    amount: n as i64,
                                    cost: 1,
                                })
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        Ok((item, sealed))
                    })
                    .expect("the step lands");
                self.public.push((item, branch));
                self.sealed
                    .extend(sealed.into_iter().map(|row| (row, branch)));
            }
            Step::Edit { item, amount } => {
                let (item, branch) = self.public[item % self.public.len()];
                let sealed: Vec<_> = (self.sealed.iter())
                    .filter(|(_, on)| *on == branch)
                    .map(|(row, _)| *row)
                    .take(3)
                    .collect();
                let hidden = |w: &mut Write<'_, Gov>| -> Result<(), worth_query_host::Error> {
                    w.set(item, Item::COST, at as i64 + 2)?;
                    sealed
                        .iter()
                        .try_for_each(|row| w.set(*row, Item::AMOUNT, at as i64))
                };
                (self.on(branch).batch().expect("a batch"))
                    .run(|w| {
                        w.set(item, Item::AMOUNT, amount)?;
                        if hiding {
                            hidden(w)?;
                        }
                        Ok(())
                    })
                    .expect("the step lands");
            }
        }
    }

    fn observe(&mut self) -> Vec<String> {
        let public: Vec<_> = self.public.iter().map(|(row, _)| *row).collect();
        (self.reader)
            .observe(&self.home, (&public, self.feature))
            .unwrap_or_else(|error| panic!("the reader observes: {} ({error})", error.spec().code))
    }
}
