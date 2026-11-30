//! The schedule, driven over generated links.
//!
//! With `WORTH_FEATURE_REFRESH_TRACE=<path>` each run is written as NDJSON,
//! which `lake exe conformance <path>` in `proofs/lean/derived_reading` checks
//! against the proved `schedule`.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use worth_query_execution::facade::primary_graph::{
    WorthQueryFeatureLinks, WorthQueryFeatureOutputChange as Change,
    WorthQueryFeatureRefreshSchedule as Schedule,
};

const CASES: u64 = 256;
const FEATURES: u64 = 9;

/// A fixed sequence, the same on every run.
struct Draws(u64);

impl Draws {
    fn one_in(&mut self, chances: u64) -> bool {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.is_multiple_of(chances)
    }

    fn features(&mut self, chances: u64) -> BTreeSet<u64> {
        (0..FEATURES).filter(|_| self.one_in(chances)).collect()
    }
}

struct Case {
    links: Vec<(u64, u64)>,
    edited: BTreeSet<u64>,
    relinked: BTreeSet<u64>,
    /// The features whose refresh changes what they produce.
    moves: BTreeSet<u64>,
}

impl Case {
    /// Every fourth case may link either way round, and so may hold a cycle.
    fn draw(case: u64) -> Self {
        let mut draws = Draws(0x9e37_79b9_7f4a_7c15 ^ (case + 1));
        let mut links = Vec::new();
        for consumer in 0..FEATURES {
            for source in 0..FEATURES {
                let ordered = (consumer * 4) % FEATURES > (source * 4) % FEATURES;
                let allowed = ordered || (case % 4 == 3 && consumer != source && draws.one_in(6));
                if allowed && draws.one_in(3) {
                    links.push((consumer, source));
                }
            }
        }
        Self {
            links,
            edited: draws.features(4),
            relinked: draws.features(6),
            moves: draws.features(2),
        }
    }

    /// The features refreshed, in order, and whether every feature settled.
    fn run(&self) -> (Vec<u64>, bool) {
        let mut links = WorthQueryFeatureLinks::default();
        for feature in 0..FEATURES {
            links.insert(feature);
        }
        for (consumer, source) in &self.links {
            links.link(*consumer, *source);
        }
        let mut schedule = Schedule::new(&links, self.edited.clone(), self.relinked.clone());
        let mut refreshed = Vec::new();
        while let Some(feature) = schedule.next_refresh() {
            refreshed.push(feature);
            let change = match self.moves.contains(&feature) {
                true => Change::Changed,
                false => Change::Unchanged,
            };
            schedule.settle(&feature, change);
        }
        (refreshed, schedule.is_settled())
    }

    fn sources(&self, consumer: u64) -> impl Iterator<Item = u64> + '_ {
        let links = self.links.iter();
        links.filter_map(move |link| (link.0 == consumer).then_some(link.1))
    }

    /// Whether repeatedly dropping the features without sources drops all.
    fn acyclic(&self) -> bool {
        let mut left: BTreeSet<_> = (0..FEATURES).collect();
        loop {
            let blocked: BTreeSet<_> = left
                .iter()
                .copied()
                .filter(|feature| self.sources(*feature).any(|source| left.contains(&source)))
                .collect();
            if blocked == left {
                return left.is_empty();
            }
            left = blocked;
        }
    }

    /// What settling every feature owes a refresh, judged from `refreshed`.
    fn owed(&self, refreshed: &BTreeSet<u64>) -> BTreeSet<u64> {
        let changed = |feature: u64| {
            let moved = refreshed.contains(&feature) && self.moves.contains(&feature);
            moved || self.edited.contains(&feature)
        };
        (0..FEATURES)
            .filter(|feature| {
                self.relinked.contains(feature) || self.sources(*feature).any(changed)
            })
            .collect()
    }

    fn trace(&self, refreshed: &[u64], settled: bool, trace: &mut String) {
        let links: Vec<_> = self.links.iter().map(|link| [link.0, link.1]).collect();
        let [edited, relinked, moves] =
            [&self.edited, &self.relinked, &self.moves].map(|set| Vec::from_iter(set));
        writeln!(
            trace,
            r#"{{"kind":"schedule","features":{FEATURES},"links":{links:?},"edited":{edited:?},"relinked":{relinked:?},"moves":{moves:?},"refreshed":{refreshed:?},"settled":{settled}}}"#,
        )
        .unwrap();
    }
}

#[test]
fn generated_links_refresh_exactly_the_moved_features_once_and_after_their_sources() {
    let mut trace = String::new();
    let mut cyclic = 0;
    for index in 0..CASES {
        let case = Case::draw(index);
        let (refreshed, settled) = case.run();
        assert_eq!(settled, case.acyclic(), "case {index}");
        cyclic += u64::from(!settled);

        let visited: BTreeSet<_> = refreshed.iter().copied().collect();
        assert_eq!(
            visited.len(),
            refreshed.len(),
            "case {index}: {refreshed:?}"
        );
        for (place, feature) in refreshed.iter().enumerate() {
            let before = &refreshed[..place];
            let late = case
                .sources(*feature)
                .find(|source| visited.contains(source) && !before.contains(source));
            assert_eq!(late, None, "case {index}: {feature} in {refreshed:?}");
        }
        if settled {
            assert_eq!(visited, case.owed(&visited), "case {index}");
        }
        case.trace(&refreshed, settled, &mut trace);
    }
    assert!(
        0 < cyclic && cyclic < CASES / 4,
        "{cyclic} cases are cyclic"
    );
    if let Ok(path) = std::env::var("WORTH_FEATURE_REFRESH_TRACE") {
        std::fs::write(path, trace).unwrap();
    }
}
