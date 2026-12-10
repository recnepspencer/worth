//! Point reads on two axes: a directory home of 1x (200) and 10x (2,000)
//! bodies, each built behind 100 checkpoints, reopened cold and warmed by
//! one read, then read 1,000 times by key through the declared ordered
//! index on one pinned snapshot: once right after that single warm-up
//! read (first touch of most pages), then three more times over the same
//! keys, interleaved across the scales (fully warm; the quietest pass of
//! each scale is kept). On the fully warm pass no read reaches the media,
//! allocations and bytes per read stay flat from 1x to 10x and median
//! latency stays within a logarithmic factor. The absolute budgets (under
//! 10 allocations, under 5 us at the median) are reported as flags, not
//! verdicts, so the gate measures v2 honestly.

use std::time::Duration;

use cad_slice_court::{
    allocations_during, expected, scope_of, Body, BodyByKey, Cast, Feature, Features, Slice,
};
use worth_query_host::{Clock, Home, PinnedSnapshot, QueryPlan, ReadAccess, SystemClock};

use crate::Medium;

const CHECKPOINTS: u32 = 100;
const READS: u32 = 1_000;
/// Warm passes per scale; the quietest is kept.
const WARM_ROUNDS: usize = 3;

/// Builds `bodies` bodies in [`CHECKPOINTS`] rounds, each one batch and
/// one checkpoint; the meshes are left out, so only rows are measured.
fn build(medium: &Medium, bodies: u32) -> (Home<Slice>, Cast) {
    let home = medium.open::<Slice>();
    let cast = Cast::register(&home).unwrap();
    let designer = home.session(cast.designer).unwrap();
    let per_round = bodies / CHECKPOINTS;
    for round in 0..CHECKPOINTS {
        let keys = round * per_round..(round + 1) * per_round;
        designer
            .batch()
            .unwrap()
            .run(|w| {
                for key in keys.clone() {
                    let features = Features::initial(key);
                    let settled = expected(1, key, features)?;
                    w.in_scope(scope_of(key));
                    let body = w.insert(Body {
                        key,
                        bounds: settled.bounds,
                        volume: settled.volume,
                        mesh: None,
                        settled_by: 1,
                    })?;
                    w.insert_owned(
                        body,
                        Feature {
                            slot: 0,
                            length: features.base,
                        },
                    )?;
                    w.insert_owned(
                        body,
                        Feature {
                            slot: 1,
                            length: features.boss,
                        },
                    )?;
                }
                Ok(())
            })
            .unwrap();
        home.checkpoint().unwrap();
    }
    drop(designer);
    (home, cast)
}

/// One pass of point reads.
#[derive(Debug)]
struct Pass {
    media_reads: u64,
    allocations: u64,
    bytes: u64,
    p50: Duration,
    p99: Duration,
}

/// One scale, reopened cold: what the open read, and the snapshot and
/// keys its passes read.
struct Scale {
    bodies: u32,
    home: Home<Slice>,
    snapshot: PinnedSnapshot<Slice>,
    keys: Vec<u32>,
    open_reads: u64,
    open_read_bytes: u64,
}

/// Reads every key of `keys` once by point query on `snapshot`.
fn pass(home: &Home<Slice>, snapshot: &PinnedSnapshot<Slice>, keys: &[u32]) -> Pass {
    let before = home.media_counters();
    let mut latencies = Vec::with_capacity(keys.len());
    let clock = SystemClock::new();
    let (found, tally) = allocations_during(|| {
        let mut found = 0usize;
        for key in keys {
            let started = clock.monotonic();
            let page = snapshot.query(BodyByKey { key: *key });
            latencies.push(clock.monotonic().saturating_duration_since(started));
            found += page.map(|page| page.rows().len()).unwrap_or(0);
        }
        found
    });
    assert_eq!(found, keys.len(), "every point read finds its one body");
    latencies.sort_unstable();
    let percentile = |at: usize| latencies[(latencies.len() - 1) * at / 100];
    let reads = u64::try_from(keys.len()).expect("a read count");
    Pass {
        media_reads: home.media_counters().since(&before).reads,
        allocations: tally.count() / reads,
        bytes: tally.bytes() / reads,
        p50: percentile(50),
        p99: percentile(99),
    }
}

/// Builds `bodies` bodies, reboots cold and warms the snapshot by one read.
fn reopen(medium: &Medium, bodies: u32) -> Scale {
    let (home, cast) = build(medium, bodies);
    let home: Home<Slice> = medium.reboot(home);
    let opened = home.media_counters();
    let snapshot = home.session(cast.designer).unwrap().pin().unwrap();
    let warm_up = snapshot.query(BodyByKey { key: 0 }).unwrap();
    let ordered = QueryPlan::Ordered {
        index: "slice.bodies_by_key",
    };
    assert_eq!(
        warm_up.plan(),
        ordered,
        "point reads run on the ordered index"
    );
    Scale {
        bodies,
        home,
        snapshot,
        keys: (0..READS).map(|read| read * 7_919 % bodies).collect(),
        open_reads: opened.reads,
        open_read_bytes: opened.read_bytes,
    }
}

impl Scale {
    fn pass(&self) -> Pass {
        pass(&self.home, &self.snapshot, &self.keys)
    }
}

/// Of several passes, the one with the lowest median: the least disturbed
/// by whatever else the machine ran meanwhile.
fn quietest(passes: Vec<Pass>) -> Pass {
    let best = passes.into_iter().min_by_key(|pass| pass.p50);
    best.expect("at least one warm pass")
}

fn report(scale: &Scale, first_touch: &Pass, warm: &Pass) {
    let micros = |at: Duration| at.as_secs_f64() * 1e6;
    println!(
        "cad-slice cold open {:>5} bodies behind {CHECKPOINTS} checkpoints: {} media reads, {} bytes",
        scale.bodies, scale.open_reads, scale.open_read_bytes,
    );
    for (posture, pass) in [("first-touch", first_touch), ("warm", warm)] {
        println!(
            "cad-slice {posture:>11} point read {:>5} bodies: {} allocs/read, {} bytes/read, \
             p50 {:.2} us, p99 {:.2} us, {} media reads",
            scale.bodies,
            pass.allocations,
            pass.bytes,
            micros(pass.p50),
            micros(pass.p99),
            pass.media_reads,
        );
    }
    if warm.allocations >= 10 {
        println!(
            "FLAG cad-slice: {} warm allocs/read at {} bodies exceeds the 10-allocation budget",
            warm.allocations, scale.bodies
        );
    }
    if warm.p50 >= Duration::from_micros(5) {
        println!(
            "FLAG cad-slice: warm p50 {:.2} us at {} bodies exceeds the 5 us budget",
            micros(warm.p50),
            scale.bodies
        );
    }
}

#[test]
fn warm_point_reads_stay_flat_from_one_to_ten_times_the_bodies() {
    let small = reopen(&Medium::dir("warm-reads-1x"), 200);
    let large = reopen(&Medium::dir("warm-reads-10x"), 2_000);
    let touched = (small.pass(), large.pass());
    // Interleaved, so drift in machine load reaches both scales alike.
    let (mut one, mut ten) = (Vec::new(), Vec::new());
    for _ in 0..WARM_ROUNDS {
        one.push(small.pass());
        ten.push(large.pass());
    }
    let (one, ten) = (quietest(one), quietest(ten));
    report(&small, &touched.0, &one);
    report(&large, &touched.1, &ten);
    assert_eq!(
        (one.media_reads, ten.media_reads),
        (0, 0),
        "a warm read never reaches the media"
    );
    assert!(
        ten.allocations <= one.allocations + one.allocations / 4 + 2,
        "allocations per warm read grew with the bodies: {one:?} -> {ten:?}"
    );
    assert!(
        ten.bytes <= one.bytes + one.bytes / 4 + 256,
        "bytes per warm read grew with the bodies: {one:?} -> {ten:?}"
    );
    assert!(
        ten.p50 <= one.p50 * 4,
        "median warm latency grew faster than a logarithmic factor: {one:?} -> {ten:?}"
    );
}
