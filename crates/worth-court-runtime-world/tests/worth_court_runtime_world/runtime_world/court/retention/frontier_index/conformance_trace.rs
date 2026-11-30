//! The real index as a conformance trace for the proved Lean model
//! (`proofs/lean/semantic_git`, `AsOfPrefixClosed`).
//!
//! Each line is one seeded index: the frontiers published as
//! `[epoch, sequence, observed]`, the pruned sequences, and every question with
//! Rust's answer. With `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the lines are
//! written to `<dir>/as_of_time.ndjson`, which `lake exe conformance` checks.
use std::fmt::Write as _;

use super::*;

struct Seed(u64);

impl Seed {
    fn below(&mut self, count: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % count
    }
}

/// The answer of a scan over the whole published list: an oracle that shares
/// neither the index's layout nor its search.
fn scanned(
    published: &[(u64, u64, u64)],
    pruned: &[u64],
    epoch: u64,
    time: u64,
) -> Result<u64, AsOfTimeDenial> {
    let mut latch = 0;
    let mut seen = false;
    let mut found = None;
    for &(_, sequence, observed) in published.iter().filter(|entry| entry.0 == epoch) {
        seen = true;
        latch = latch.max(observed);
        if latch <= time {
            found = Some(sequence);
        }
    }
    match found {
        _ if !seen => Err(AsOfTimeDenial::IncomparableTimeEpoch),
        None => Err(AsOfTimeDenial::NoFrontierBeforeTime),
        Some(sequence) if pruned.contains(&sequence) => {
            Err(AsOfTimeDenial::HistoryUnavailable { sequence })
        }
        Some(sequence) => Ok(sequence),
    }
}

fn written(answer: Result<u64, AsOfTimeDenial>) -> String {
    match answer {
        Ok(sequence) => format!("[\"frontier\",{sequence}]"),
        Err(AsOfTimeDenial::HistoryUnavailable { sequence }) => {
            format!("[\"history_unavailable\",{sequence}]")
        }
        Err(AsOfTimeDenial::NoFrontierBeforeTime) => "[\"no_frontier_before_time\",0]".to_owned(),
        Err(AsOfTimeDenial::IncomparableTimeEpoch) => "[\"incomparable_epoch\",0]".to_owned(),
    }
}

#[test]
fn as_of_time_answers_match_a_scan_of_every_published_frontier() {
    let mut trace = String::new();
    let mut seed = Seed(0x5eed);
    let mut dispositions = BTreeSet::new();
    for _ in 0..120 {
        let mut sequence = 0;
        let published: Vec<_> = (0..seed.below(24))
            .map(|_| {
                sequence += 1 + seed.below(3);
                (seed.below(2), sequence, 10 + seed.below(40))
            })
            .collect();
        let pruned: Vec<u64> = published
            .iter()
            .map(|entry| entry.1)
            .filter(|_| seed.below(3) == 0)
            .collect();
        let index = index(&published);
        let mut asked = String::new();
        for epoch in 0..3 {
            for time in (0..=60).step_by(3) {
                let answered = answer(&index, at(epoch, time), &pruned);
                assert_eq!(answered, scanned(&published, &pruned, epoch, time));
                let written = written(answered);
                dispositions.insert(written.split(',').next().unwrap().to_owned());
                let comma = if asked.is_empty() { "" } else { "," };
                write!(asked, "{comma}[{epoch},{time},{written}]").unwrap();
            }
        }
        let published: Vec<_> = published
            .iter()
            .map(|(epoch, sequence, observed)| [*epoch, *sequence, *observed])
            .collect();
        writeln!(
            trace,
            r#"{{"published":{published:?},"pruned":{pruned:?},"asked":[{asked}]}}"#
        )
        .unwrap();
    }
    assert_eq!(dispositions.len(), 4, "every disposition is exercised");
    if let Ok(dir) = std::env::var("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(format!("{dir}/as_of_time.ndjson"), trace).unwrap();
    }
}
