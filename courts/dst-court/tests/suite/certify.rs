//! The certification kit: a declared program certified against the host's
//! laws by a seeded matrix, supplying only its world and its workload
//! ([`Certifiable`]). Twin worlds run the same workload, the second also
//! writing what the reader may not observe; the reader keeps each query the
//! program names live through a [`Lens`]. After every step three oracles
//! judge each twin:
//!
//! - Fresh-View Equivalence: every live page, rebuilt from its frames, and
//!   every live fold answer what a fresh read answers ([`lens`]);
//! - the Zero-Write Read-Only Law: judging, which reads every surface and
//!   the program's own observation, moves no durable byte and no head;
//! - Twin-World Non-Interference: the reader sees the same frames, row
//!   counts, folds and observation in both twins.
//!
//! `host_session_dst` holds its surfaces through the same [`Lens`];
//! [`governed`] certifies the governance program.

mod governed;
mod lens;

use dst_court::{Rng, Trace};
use worth_query_decl::{Declares, WorthQuery};
use worth_query_host::{DisclosureFingerprint, Home, MediaCounterSnapshot, Session};

pub use lens::{e, Lens, Seen};

/// A live surface the kit judges, whatever query it holds.
pub trait Judge<P> {
    fn judge(&mut self, reader: &Session<P>, posture_moved: bool) -> Result<Seen, String>;
}

impl<P: Declares<Q>, Q: WorthQuery> Judge<P> for Lens<P, Q> {
    fn judge(&mut self, reader: &Session<P>, posture_moved: bool) -> Result<Seen, String> {
        Lens::judge(self, reader, posture_moved)
    }
}

/// A program under certification: its world, its reader and its workload.
pub trait Certifiable: Sized {
    type Program;

    /// A fresh world; every call builds the same one.
    fn create() -> Self;

    fn home(&self) -> &Home<Self::Program>;

    /// The principal whose surfaces are certified.
    fn reader(&self) -> &Session<Self::Program>;

    /// The reader's lenses, one per query the program names.
    fn lenses(
        reader: &Session<Self::Program>,
    ) -> Result<Vec<Box<dyn Judge<Self::Program>>>, String>;

    /// Runs one workload step drawn from `rng`; the `hidden` twin also
    /// writes what the reader may not observe. How the step reads.
    fn step(&mut self, rng: &mut Rng, hidden: bool) -> String;

    /// What the reader observes beyond its lenses, free of entity ids,
    /// which twins mint apart.
    fn observe(&self) -> Result<String, String>;
}

/// One twin under judgment: its world, its lenses and the reader's
/// posture at the last judgment.
struct Twin<W: Certifiable> {
    world: W,
    lenses: Vec<Box<dyn Judge<W::Program>>>,
    posture: Option<DisclosureFingerprint>,
}

/// Certifies `W` for one seed of `steps` workload steps.
pub fn certify<W: Certifiable>(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let mut twins = [0, 1].map(|_| {
        let world = W::create();
        let lenses = W::lenses(world.reader()).expect("the lenses open");
        Twin {
            world,
            lenses,
            posture: None,
        }
    });
    for step in 0..steps {
        let drawn = rng.next_u64();
        let mut seen = Vec::new();
        for (index, twin) in twins.iter_mut().enumerate() {
            let said = twin.world.step(&mut Rng::new(drawn), index == 1);
            if index == 0 {
                trace.op(step, &said);
            }
            let judged = judge(twin).unwrap_or_else(|failure| panic!("twin {index}: {failure}"));
            seen.push(judged);
        }
        assert_eq!(seen[0], seen[1], "twin non-interference");
        trace.note(format!("{:?}", seen[0]));
    }
}

/// What the reader of `twin` sees now, judged by Fresh-View Equivalence
/// and the Zero-Write Read-Only Law.
fn judge<W: Certifiable>(twin: &mut Twin<W>) -> Result<(Vec<Seen>, String), String> {
    let (world, lenses) = (&twin.world, &mut twin.lenses);
    let reader = world.reader();
    let before = (writes(world.home()), reader.pin().map_err(e)?.commit());
    let posture = reader
        .pin()
        .map_err(e)?
        .disclosure_fingerprint()
        .map_err(e)?;
    let moved = twin.posture.is_some_and(|last| last != posture);
    twin.posture = Some(posture);
    let seen = (lenses.iter_mut())
        .map(|lens| lens.judge(reader, moved))
        .collect::<Result<Vec<_>, String>>()?;
    let observed = world.observe()?;
    let after = (writes(world.home()), reader.pin().map_err(e)?.commit());
    match after == before {
        true => Ok((seen, observed)),
        false => Err(format!(
            "zero-write: judging moved the home: {before:?} -> {after:?}"
        )),
    }
}

/// What the home's media wrote, reads aside.
fn writes<P>(home: &Home<P>) -> MediaCounterSnapshot {
    let mut counters = home.media_counters();
    (counters.reads, counters.read_bytes) = (0, 0);
    counters
}
