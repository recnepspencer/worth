//! The certification kit: a declared program certified against the host's
//! laws by a seeded matrix, supplying only its world and its workload
//! ([`Certifiable`]). Twin worlds run the same workload, the second also
//! writing what the reader may not observe; the reader keeps each query the
//! program names live through a [`Lens`]. Each step is a workload step, an
//! action the home must refuse, or a cold reopen; after it three oracles
//! judge each twin:
//!
//! - Fresh-View Equivalence: every live page, rebuilt from its frames, and
//!   every live fold and grouping answer what a fresh read answers
//!   ([`lens`]);
//! - the Zero-Write Read-Only Law: judging, which reads every surface and
//!   the program's own observation, moves no durable byte and no head;
//! - Twin-World Non-Interference: the reader sees the same frames, rows,
//!   pages, costs, folds, posture moves and observation in both twins, and
//!   every refusal is told by the same code.
//!
//! Refusals and reopens are judged by two more laws ([`laws`]): a refused
//! action moves nothing, before or after a cold reopen, and a cold reopen
//! reproduces everything the reader read before it. The matrix as a whole
//! must exercise every frame, delta, page walk, step and refusal class it
//! names ([`coverage`]).
//!
//! `host_session_dst` holds its surfaces through the same [`Lens`];
//! [`governed`] certifies the governance program.

use worth_query_ops::PinnedSnapshotOpsExt;
mod coverage;
mod governed;
mod grouped;
mod laws;
mod lens;
mod told;

use dst_court::{Rng, Trace};
use worth_query_decl::lowering::{Declares, Entity, ProgramScope, Query, WorthQuery};
use worth_query_host::{Home, Session};
use worth_query_ops::{DisclosureFingerprint, MediaCounterSnapshot};

pub use coverage::Tally;
pub use lens::{e, Lens, Seen};

/// A live surface the kit judges, whatever query it holds.
pub trait Judge<P: ProgramScope> {
    fn judge(&mut self, reader: &Session<P>, posture_moved: bool) -> Result<Seen, String>;

    /// What the reader reads afresh through it.
    fn fresh(&self, reader: &Session<P>) -> Result<String, String>;

    /// The wakes each of its live surfaces delivered so far.
    fn wakes(&self) -> Vec<u64>;
}

impl<P: ProgramScope + Declares<Query, Q> + Declares<Entity, Q::From>, Q: WorthQuery> Judge<P>
    for Lens<P, Q>
{
    fn judge(&mut self, reader: &Session<P>, posture_moved: bool) -> Result<Seen, String> {
        Lens::judge(self, reader, posture_moved)
    }

    fn fresh(&self, reader: &Session<P>) -> Result<String, String> {
        Lens::fresh(self, reader)
    }

    fn wakes(&self) -> Vec<u64> {
        Lens::wakes(self)
    }
}

/// A program under certification: its world, its reader and its workload.
pub trait Certifiable: Sized {
    type Program: ProgramScope;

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

    /// Attempts a write, action or merge drawn from `rng` that the home
    /// must refuse: which, and how it was refused, by code; an error when
    /// it landed instead.
    fn refuse(&mut self, rng: &mut Rng) -> Result<String, String>;

    /// Closes the home and opens it again cold from its media, with every
    /// session.
    fn reopen(&mut self);

    /// What the reader observes beyond its lenses, free of entity ids,
    /// which twins mint apart.
    fn observe(&self) -> Result<String, String>;
}

/// What a step is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Workload,
    Refusal,
    Reopen,
}

impl Kind {
    fn of(drawn: u64) -> Self {
        match drawn % 16 {
            0 => Self::Reopen,
            1 | 2 => Self::Refusal,
            _ => Self::Workload,
        }
    }
}

/// One twin under judgment: its world, its lenses and the reader's
/// posture at the last judgment.
struct Twin<W: Certifiable> {
    world: W,
    lenses: Vec<Box<dyn Judge<W::Program>>>,
    posture: Option<DisclosureFingerprint>,
}

impl<W: Certifiable> Twin<W> {
    fn open(world: W) -> Self {
        let lenses = W::lenses(world.reader()).expect("the lenses open");
        Self {
            world,
            lenses,
            posture: None,
        }
    }
}

/// What one twin answered a step and saw after it, and whether the
/// reader's posture moved. The posture's own bytes fold the stamps of the
/// authority rows deciding it, which count every commit before them, so
/// twins compare only whether it moved, as they compare no heads.
type Judged = (String, Vec<Seen>, String, bool);

/// Certifies `W` for one seed of `steps` steps, noting what it exercised
/// in `tally`.
pub fn certify<W: Certifiable>(seed: u64, steps: usize, trace: &mut Trace, tally: &mut Tally) {
    let mut rng = Rng::new(seed);
    let mut twins = [0, 1].map(|_| Twin::open(W::create()));
    for step in 0..steps {
        let drawn = rng.next_u64();
        let kind = Kind::of(drawn);
        let mut judged: Vec<Judged> = Vec::new();
        for (index, twin) in twins.iter_mut().enumerate() {
            let mut rng = Rng::new(drawn);
            let said = match kind {
                Kind::Workload => Ok(twin.world.step(&mut rng, index == 1)),
                Kind::Refusal => laws::refused(twin, &mut rng),
                Kind::Reopen => laws::reopened(twin).map(|()| "cold reopen".to_owned()),
            };
            if index == 0 {
                trace.op(step, format!("{kind:?}: {said:?}"));
            }
            let seen = said
                .and_then(|said| {
                    judge(twin).map(|(seen, observed, moved)| (said, seen, observed, moved))
                })
                .unwrap_or_else(|failure| panic!("twin {index}: {failure}"));
            judged.push(seen);
        }
        assert_eq!(judged[0], judged[1], "twin non-interference");
        trace.note(format!("{:?}", judged[0]));
        let (said, seen, ..) = &judged[0];
        tally.note(kind, said, seen);
    }
}

/// What the reader of `twin` sees now, judged by Fresh-View Equivalence
/// and the Zero-Write Read-Only Law.
fn judge<W: Certifiable>(twin: &mut Twin<W>) -> Result<(Vec<Seen>, String, bool), String> {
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
        true => Ok((seen, observed, moved)),
        false => Err(format!(
            "zero-write: judging moved the home: {before:?} -> {after:?}"
        )),
    }
}

/// What the home's media wrote, reads aside.
fn writes<P: ProgramScope>(home: &Home<P>) -> MediaCounterSnapshot {
    let mut counters = worth_query_ops::OpsHome::new(home).media_counters();
    (counters.reads, counters.read_bytes) = (0, 0);
    counters
}
