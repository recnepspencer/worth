//! What a certification matrix exercised, and the floors it must reach: a
//! frame of every kind under every pace, every kind of row delta and
//! bucket change, a page walk that crosses pages and one that serves an
//! empty page, and every workload step and refusal class the program
//! names. A law judged over nothing passes vacuously; a floor turns a
//! generator or schema change that starves one into a failure.

use std::collections::BTreeMap;

use super::lens::PACES;
use super::{Kind, Seen};

const FRAMES: [&str; 4] = ["reset", "delta", "pending", "quiet"];

#[derive(Debug, Default)]
pub struct Tally {
    /// Per pace, the frames of each kind delivered.
    frames: [[u64; FRAMES.len()]; PACES.len()],
    /// Row deltas told, by their kind.
    deltas: BTreeMap<&'static str, u64>,
    /// Grouped frames' bucket changes told, by their kind.
    buckets: BTreeMap<&'static str, u64>,
    /// Page walks that crossed more than one page.
    paged: u64,
    /// Page walks that served a page holding no row.
    empty: u64,
    /// Steps taken, by what they were.
    steps: BTreeMap<String, u64>,
}

impl Tally {
    /// Notes a step of `kind` that answered `said`, and what its reader saw.
    /// A workload step the home refused, or that changed nothing, is told
    /// apart from one that landed, so a floor on a step is met only by one
    /// that landed a change.
    pub fn note(&mut self, kind: Kind, said: &str, seen: &[Seen]) {
        let first = |at: char| said.split(at).next().unwrap_or(said).to_owned();
        let class = match kind {
            Kind::Workload if said.contains("refused") || said.contains("Err(") => {
                format!("{} refused", first(' '))
            }
            Kind::Workload if said.ends_with(" idle") => format!("{} idle", first(' ')),
            Kind::Workload => first(' '),
            Kind::Refusal => first(':'),
            Kind::Reopen => "reopen".to_owned(),
        };
        *self.steps.entry(class).or_default() += 1;
        for lens in seen {
            self.lens(lens);
        }
    }

    fn lens(&mut self, seen: &Seen) {
        for (pace, (frame, told)) in seen.frames.iter().zip(&seen.told).enumerate() {
            if let Some(kind) = FRAMES.iter().position(|kind| kind == frame) {
                self.frames[pace][kind] += 1;
            }
            if *frame == "delta" {
                for line in told {
                    let kind = ["enter", "update", "leave"]
                        .into_iter()
                        .find(|kind| line.starts_with(kind));
                    *self.deltas.entry(kind.unwrap_or("other")).or_default() += 1;
                }
            }
        }
        if let Some(grouped) = &seen.grouped {
            for kind in ["reset", "Upsert", "Remove"] {
                if grouped.told.contains(kind) {
                    *self.buckets.entry(kind).or_default() += 1;
                }
            }
        }
        self.paged += u64::from(seen.pages.len() > 1);
        self.empty += u64::from(seen.pages.iter().any(Vec::is_empty));
    }

    /// Asserts every floor, `steps` naming the workload steps and refusal
    /// classes the program must have taken. A replay of one seed
    /// (`WORTH_DST_SEED`) is not held to them.
    pub fn floors(&self, steps: &[&str]) {
        eprintln!("certify coverage: {self:?}");
        if std::env::var("WORTH_DST_SEED").is_ok() {
            return;
        }
        for (pace, frames) in PACES.iter().zip(&self.frames) {
            for (kind, count) in FRAMES.iter().zip(frames) {
                // An immediate page never holds a change back.
                let held_back = *kind == "pending" && *pace == PACES[0];
                assert!(
                    held_back || *count > 0,
                    "coverage: the {pace} page never delivered a {kind} frame: {self:?}"
                );
            }
        }
        for kind in ["enter", "update", "leave"] {
            assert!(
                self.deltas.get(kind).is_some_and(|n| *n > 0),
                "coverage: no frame told a row delta `{kind}`: {self:?}"
            );
        }
        for kind in ["reset", "Upsert", "Remove"] {
            assert!(
                self.buckets.get(kind).is_some_and(|n| *n > 0),
                "coverage: no grouped frame told a bucket `{kind}`: {self:?}"
            );
        }
        assert!(
            self.paged > 0 && self.empty > 0,
            "coverage: no page walk crossed pages, or none served an empty page: {self:?}"
        );
        for step in steps.iter().chain(&["reopen"]) {
            assert!(
                self.steps.get(*step).is_some_and(|n| *n > 0),
                "coverage: the matrix never took a `{step}` step: {self:?}"
            );
        }
    }
}
