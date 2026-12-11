//! Cube features discover their dependencies during evaluation.
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use worth_exec::{
    CancellationToken, ChargedBytes, Error, ExecutionBudget, ExecutionRequestPolicy, Work,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Feature {
    Cube,
    Fillet,
    LeftBoss,
    RightBoss,
    Hole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Entity {
    Solid,
    Edge(u8),
    Left,
    Right,
    Top,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Field {
    Shape,
    Radius,
    Extrusion,
    Bore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Aabb {
    low: [i32; 3],
    high: [i32; 3],
}

impl Aabb {
    fn overlaps(self, other: Self) -> bool {
        (0..3).all(|axis| self.low[axis] <= other.high[axis] && other.low[axis] <= self.high[axis])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Footprint {
    reads: Vec<(Entity, Field)>,
    writes: Vec<(Entity, Field)>,
    bounds: Aabb,
}

impl Footprint {
    fn conflicts(settled: &[Self], next: &Self) -> bool {
        settled.iter().any(|prior| {
            prior
                .writes
                .iter()
                .any(|key| next.reads.contains(key) || next.writes.contains(key))
                || prior.bounds.overlaps(next.bounds)
        })
    }
}

impl Feature {
    fn footprint(self, deep: bool) -> Footprint {
        use Entity::{Edge, Left, Right, Solid, Top};
        use Field::{Bore, Extrusion, Radius, Shape};
        let (writes, low, high) = match self {
            Self::Cube => (vec![(Solid, Shape)], [0, 0, 0], [10, 10, 10]),
            Self::Fillet => (
                (1..=4).map(|edge| (Edge(edge), Radius)).collect(),
                [0, 0, 0],
                [10, 10, 1],
            ),
            Self::LeftBoss => (vec![(Left, Extrusion)], [-3, 4, 4], [0, 6, 6]),
            Self::RightBoss => (vec![(Right, Extrusion)], [10, 4, 4], [13, 6, 6]),
            Self::Hole => (
                vec![(Top, Bore)],
                [-1, 4, if deep { 3 } else { 8 }],
                [1, 6, 10],
            ),
        };
        let reads = if self == Self::Cube {
            vec![]
        } else {
            vec![(Solid, Shape)]
        };
        Footprint {
            reads,
            writes,
            bounds: Aabb { low, high },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Cut {
    feature: Feature,
    bounds: Aabb,
    intersects: Vec<Feature>,
}

// Hold the first arrivals until all four evaluations are live. A broken
// serial implementation fails within the timeout instead of hanging.
#[derive(Default)]
struct Arrivals(Mutex<Vec<(Feature, usize)>>, Condvar);

impl Arrivals {
    fn record(&self, feature: Feature, base_len: usize, parallel: bool) {
        let mut log = self.0.lock().unwrap();
        log.push((feature, base_len));
        if parallel && base_len == 1 {
            self.1.notify_all();
            let (log, _) = self
                .1
                .wait_timeout_while(log, Duration::from_secs(5), |log| log.len() < 5)
                .unwrap();
            assert_eq!(log.len(), 5);
        }
    }
}

fn pipeline(deep: bool) {
    use Feature::{Cube, Fillet, Hole, LeftBoss, RightBoss};
    let features = [Cube, Fillet, LeftBoss, RightBoss, Hole];
    let run = |policy: ExecutionRequestPolicy| {
        let work = Work::new(
            policy,
            ExecutionBudget::UNLIMITED,
            CancellationToken::never(),
        );
        let arrivals = Arrivals::default();
        let state = work
            .speculate_ordered_waves(
                &Vec::<Cut>::new(),
                &features,
                |state, feature| *feature == Cube || !state.is_empty(),
                |child, state, &feature| {
                    arrivals.record(feature, state.len(), policy.max_workers().get() > 1);
                    let footprint = feature.footprint(deep);
                    let bounds = footprint.bounds;
                    let intersects: Vec<_> = state
                        .iter()
                        .filter(|prior| bounds.overlaps(prior.bounds))
                        .map(|prior| prior.feature)
                        .collect();
                    child.charge(1 + intersects.len() as u64, ChargedBytes::new(8))?;
                    Ok::<_, Error>((
                        Cut {
                            feature,
                            bounds,
                            intersects,
                        },
                        footprint,
                    ))
                },
                Footprint::conflicts,
                |state, cut, footprint| {
                    state.push(cut);
                    Ok(footprint)
                },
            )
            .unwrap();
        ((state, work.ledger()), arrivals.0.into_inner().unwrap())
    };
    let (serial, serial_log) = run(ExecutionRequestPolicy::Serial);
    let (parallel, log) = run(ExecutionRequestPolicy::Automatic(4.try_into().unwrap()));
    assert_eq!(parallel, serial);
    assert_eq!(serial_log.len(), 5);
    assert_eq!(
        parallel.0.iter().map(|cut| cut.feature).collect::<Vec<_>>(),
        features
    );
    assert_eq!(
        parallel.0.last().unwrap().intersects,
        if deep {
            vec![Cube, LeftBoss]
        } else {
            vec![Cube]
        }
    );
    assert_eq!(parallel.1.charged_bytes(), ChargedBytes::new(40));
    assert_eq!(log[0], (Cube, 0));
    for feature in &features[1..] {
        assert_eq!(
            log.iter().filter(|entry| **entry == (*feature, 1)).count(),
            1
        );
    }
    assert_eq!(&log[5..], if deep { &[(Hole, 4)][..] } else { &[] });
}

#[test]
fn disjoint_features_settle_from_one_shared_cube_without_retries() {
    pipeline(false);
}

#[test]
fn only_the_piercing_hole_replays_after_the_left_boss() {
    pipeline(true);
}
