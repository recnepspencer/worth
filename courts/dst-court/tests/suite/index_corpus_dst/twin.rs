//! One of the two homes: its disk, its process and what it must hold.

use std::sync::Arc;

use dst_court::Rng;
use worth_home::{Home, HomeConfig};
use worth_relational::{Error, MAIN};
use worth_store::{FaultPlan, RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp};

use super::declared::schema;
use super::model::{admit, write, Edit, Model};
use super::HOME;
use crate::suite::power_loss::{crash_within, crashed};

/// When the disk failed under a commit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Crash {
    Before,
    After,
}

pub(super) struct Twin {
    pub(super) model: Model,
    rng: Rng,
    clock: Arc<ManualClock>,
    disk: RamDisk,
    home: Option<Home>,
}

fn open(disk: &RamDisk, clock: &Arc<ManualClock>, plan: FaultPlan) -> Result<Home, Error> {
    let config = HomeConfig::new(HOME, clock.clone()).birth_key(crate::suite::birth_key());
    Home::open(RamMedia::with_faults(disk, plan), schema(), config).map(|(home, _)| home)
}

impl Twin {
    pub(super) fn new(rng: Rng) -> Self {
        let disk = RamDisk::new();
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let home = open(&disk, &clock, FaultPlan::none()).expect("a fresh disk opens");
        home.act(MAIN, admit).expect("the home takes its readers");
        Self {
            model: Model::default(),
            rng,
            clock,
            disk,
            home: Some(home),
        }
    }

    fn home(&self) -> &Home {
        self.home.as_ref().expect("the home is open")
    }

    /// A process that exits, and often a new one whose disk will fail.
    pub(super) fn reopen(&mut self) {
        self.home = None;
        loop {
            let plan = if self.rng.chance(1, 2) {
                crash_within(&mut self.rng, 400)
            } else {
                FaultPlan::none()
            };
            match open(&self.disk, &self.clock, plan) {
                Ok(home) => break self.home = Some(home),
                Err(error) if crashed(&error) => self.disk.crash(),
                Err(error) => panic!("the home did not reopen: {error:?}"),
            }
        }
    }

    pub(super) fn lose_power(&mut self) {
        self.disk.crash();
        self.reopen();
    }

    /// What `ask` answers, from as many processes as it takes.
    pub(super) fn ask<T>(&mut self, ask: impl Fn(&Home) -> Result<T, Error>) -> T {
        loop {
            match ask(self.home()) {
                Ok(answer) => return answer,
                Err(error) if crashed(&error) => self.lose_power(),
                Err(error) => panic!("the home refused: {error:?}"),
            }
        }
    }

    /// Commits `edits` once, again if a crash lost them, and says when the
    /// disk failed under them.
    pub(super) fn commit(&mut self, edits: &[Edit]) -> Vec<Crash> {
        let head = |home: &Home| home.branch(MAIN).map(|branch| branch.head());
        let before = self.ask(head);
        let mut crashes = Vec::new();
        while crashes.last() != Some(&Crash::After) {
            let acted =
                (self.home()).act(MAIN, |tx| edits.iter().try_for_each(|edit| write(tx, edit)));
            match acted {
                Ok(_) => break,
                Err(error) if crashed(&error) => {
                    self.lose_power();
                    crashes.push(if self.ask(head) == before {
                        Crash::Before
                    } else {
                        Crash::After
                    });
                }
                Err(error) => panic!("the home refused {edits:?}: {error:?}"),
            }
        }
        for edit in edits {
            self.model.apply(edit);
        }
        crashes
    }
}
