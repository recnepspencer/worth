//! C6, twin-world disclosure non-interference on diff, preview and live
//! surfaces: two homes run the same public history, a public reader with
//! enter on both branches (and merge on main, which discloses no row)
//! reading only the open scope; the second twin's batches also write
//! sealed rows, edit the open rows' sensitive cost, and once land more
//! than 4096 sealed rows in one commit. The reader's transcript
//! ([`transcript`]) is byte-identical across the twins after every step.
//!
//! A second matrix also refiles a sealed row into a fresh sealed folder at
//! every hidden edit: a move of the filing relation grants inherit through,
//! so of the branch's relation epoch. Every observation stays identical
//! there too, the stream's deliveries and wakes included; only the memo's
//! hit counts and the live aggregate's refresh work, which key on the
//! relation epoch, may differ.

mod transcript;

use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, BranchId, Draft, EntityId, GrantTarget, Home, RamDisk, Run, Session, MAIN,
};

use super::super::governed_home::{
    self, administer, administrator, allow, Edit, FiledIn, Folder, Gov, Item, SetClock, LIFECYCLE,
    OPEN, SEALED, START,
};
use super::super::matrix_run::run_matrix;
use transcript::Reader;

pub const MATRIX: Matrix = Matrix::new("hidden_writes_never_move_the_public_transcript", 8, 20);
pub const RELATION_MATRIX: Matrix = Matrix::new(
    "hidden_relation_moves_never_move_the_public_transcript",
    8,
    20,
);
/// The transcript lines that count cost keyed on the relation epoch.
const EPOCH_COSTS: [&str; 2] = ["memo ", "live refresh work "];
/// More sealed rows than a disclosed diff's row cap.
const LARGE: usize = 4_200;

#[test]
fn hidden_writes_never_move_the_public_transcript() {
    run_matrix(&MATRIX, |seed, steps, trace| {
        twins(seed, steps, trace, false)
    });
}

#[test]
fn hidden_relation_moves_never_move_the_public_transcript() {
    run_matrix(&RELATION_MATRIX, |seed, steps, trace| {
        twins(seed, steps, trace, true)
    });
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
    /// The sealed folder each refiled sealed row is filed in now.
    filed: Vec<(EntityRef<Item>, EntityRef<Folder>)>,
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
        refile: bool,
    },
}

fn twins(seed: u64, steps: usize, trace: &mut Trace, refile: bool) {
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
                refile,
            },
        };
        trace.op(step, format!("{drawn:?}"));
        for (twin, world) in twins.iter_mut().enumerate() {
            world.apply(drawn, twin == 1, step);
        }
        let [plain, hiding] = &mut twins;
        let (plain, hiding) = (plain.observe(), hiding.observe());
        for (line, (a, b)) in plain.iter().zip(&hiding).enumerate() {
            if refile && EPOCH_COSTS.iter().any(|cost| a.starts_with(cost)) {
                continue;
            }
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
            filed: Vec::new(),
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
                let session = self.on(branch);
                let ((item, sealed), _) = session
                    .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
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
                    .and_then(Acted::executed)
                    .expect("the step lands");
                self.public.push((item, branch));
                self.sealed
                    .extend(sealed.into_iter().map(|row| (row, branch)));
            }
            Step::Edit {
                item,
                amount,
                refile,
            } => {
                let (item, branch) = self.public[item % self.public.len()];
                let sealed: Vec<_> = (self.sealed.iter())
                    .filter(|(_, on)| *on == branch)
                    .map(|(row, _)| *row)
                    .take(3)
                    .collect();
                // The first sealed row on the branch moves to a fresh sealed
                // folder, leaving the one it was filed in.
                let refiled = sealed.first().copied().filter(|_| refile);
                let left = (self.filed.iter())
                    .find(|(row, _)| Some(*row) == refiled)
                    .map(|(_, folder)| *folder);
                let hidden = |w: &mut Draft<'_, Gov, Edit>| {
                    w.set(item, Item::COST, at as i64 + 2)?;
                    for row in &sealed {
                        w.set(*row, Item::AMOUNT, at as i64)?;
                    }
                    let Some(row) = refiled else {
                        return Ok(None);
                    };
                    if let Some(folder) = left {
                        w.unrelate::<FiledIn>(row, folder)?;
                    }
                    let folder = w.in_scope(SEALED).insert(Folder { label: at as i64 })?;
                    w.relate::<FiledIn>(row, folder)?;
                    Ok::<_, worth_query_host::Error>(Some((row, folder)))
                };
                let session = self.on(branch);
                let (moved, _) = session
                    .act::<Edit, _>(Run::Fresh, item.id(), None, |w| {
                        w.set(item, Item::AMOUNT, amount)?;
                        match hiding {
                            true => hidden(w),
                            false => Ok(None),
                        }
                    })
                    .and_then(Acted::executed)
                    .expect("the step lands");
                if let Some((row, folder)) = moved {
                    self.filed.retain(|(filed, _)| *filed != row);
                    self.filed.push((row, folder));
                }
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
