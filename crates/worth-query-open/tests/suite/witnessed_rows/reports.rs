//! What the suite asks of the yard's clashes, and the recipes that answer.
use std::sync::{Arc, Mutex};
use worth_query_ops::OpsReadExt;

use worth_query_decl::WorthBinaryValue;
use worth_query_open::HomeBuilder;

use super::*;
use crate::suite::fixture::{answered, Interlude};

/// The part whose clashes are counted, and the one that shows the number.
#[derive(Clone, Copy, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = shown_on, name = "yard.clashes_of")]
pub struct ClashesOf {
    pub part: EntityRef<Part>,
    pub shown_on: EntityRef<Part>,
}

/// The band the clash with `right` is in, or zero while none is shown,
/// asked through a chain of `depth` reports.
#[derive(Clone, Copy, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "yard.clash_band")]
pub struct Band {
    pub right: EntityRef<Part>,
    pub depth: u32,
    /// Whether a report also asks what its child asked first.
    pub shared: bool,
}

/// The depths reported, in order, and a hold on each report once it has
/// read what it answers.
#[derive(Clone, Default)]
pub(super) struct Reports {
    ran: Arc<Mutex<Vec<u32>>>,
    pub(super) hold: Interlude,
}

impl Reports {
    pub(super) fn take(&self) -> Vec<u32> {
        std::mem::take(&mut *self.ran.lock().unwrap())
    }

    /// `home` with every recipe of the yard, watched here.
    pub(super) fn install(&self, home: HomeBuilder<Yard>) -> HomeBuilder<Yard> {
        let Self { ran, hold } = self.clone();
        home.bind_recipe::<ClashCount>(|reads, asked| {
            let page = reads.pairs::<Meet>(worth_query_ops::PairQuery::Right(asked.part))?;
            Ok(page.complete().unwrap().len() as u64)
        })
        .bind_recipe::<PartGap>(|reads, part| Ok(reads.view(*part)?.gap))
        .bind_recipe::<Report>(move |reads, asked| {
            ran.lock().unwrap().push(asked.depth);
            let below = |by| {
                let depth = asked.depth - by;
                reads.ask::<Report>(&Band { depth, ..*asked }).map(answered)
            };
            let band = match asked.depth {
                0 => {
                    let page =
                        reads.pairs::<Meet>(worth_query_ops::PairQuery::Right(asked.right))?;
                    shown(page).first().map_or(0, |row| 1 + row.1 / 10)
                }
                _ => below(1)?,
            };
            if asked.shared && asked.depth >= 2 {
                assert_eq!(below(2)?, band);
            }
            hold.pause();
            Ok(band)
        })
    }
}

/// The yard with its reports watched.
pub(super) fn reporting(disk: &RamDisk, readable: &[ScopeKey]) -> (World, Reports) {
    let reports = Reports::default();
    let home = reports.install(settling(disk, false)).open().unwrap().0;
    let world = enroll(home, readable);
    edit_ops(&world.author, vec![meet_op(world.parts)]);
    (world, reports)
}

impl World {
    /// The band of the third part's clash, through `depth` reports.
    pub(super) fn band(&self, depth: u32) -> Band {
        Band {
            right: self.parts[2],
            depth,
            shared: false,
        }
    }
}
