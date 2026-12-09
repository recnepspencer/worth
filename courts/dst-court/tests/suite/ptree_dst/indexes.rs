//! The three secondary indexes built on `PTree` — spatial boxes, closed
//! intervals and term postings — each over its own faulting store and each
//! checked against a brute-force ground truth after every step.

use std::collections::{BTreeMap, BTreeSet};

use dst_court::{Fault, FaultNodeStore, Rng, Trace};
use worth_ptree::{
    Aabb, BoxSummary, Count, GridKey, Interval, IntervalIndex, IntervalSummary, Postings,
    SpatialIndex,
};

type BoxStore = FaultNodeStore<GridKey<u32>, Aabb, BoxSummary>;
type SpanStore = FaultNodeStore<(i32, u32), i32, IntervalSummary<i32>>;
type TermStore = FaultNodeStore<(u16, u64), (), Count>;

const IDS: u64 = 48;
const TERMS: u64 = 24;
const DOCS: u64 = 40;

pub struct Indexes {
    boxes: (BoxStore, SpatialIndex<u32, BoxStore>, BTreeMap<u32, Aabb>),
    spans: (
        SpanStore,
        IntervalIndex<i32, u32, SpanStore>,
        BTreeMap<(i32, u32), i32>,
    ),
    terms: (TermStore, Postings<u16, TermStore>, BTreeSet<(u16, u64)>),
}

/// Keeps `next` when it succeeded; a fault must leave `old` intact, which
/// the caller's model (unchanged) then verifies.
fn settle<T>(old: &mut T, next: Result<T, Fault>, trace: &mut Trace) -> bool {
    match next {
        Ok(next) => {
            *old = next;
            true
        }
        Err(Fault::Injected) => {
            trace.note("refused by an injected fault");
            false
        }
        Err(other) => panic!("store contract violated: {other:?}"),
    }
}

fn random_box(rng: &mut Rng) -> Aabb {
    let reach = *rng
        .pick(&[64_u64, 2_000, 40_000, 1 << 22])
        .expect("a pick from a non-empty pool");
    let mut min = [0_i64; 3];
    let mut max = [0_i64; 3];
    for axis in 0..3 {
        min[axis] = rng.range(0, 200_000) as i64 - 100_000;
        max[axis] = min[axis] + rng.below(reach) as i64;
    }
    Aabb::new(min, max).expect("in-range, ordered corners")
}

impl Indexes {
    pub fn new(rng: &mut Rng) -> Self {
        let boxes = BoxStore::new(rng.split(), 1 + rng.index(6));
        let spans = SpanStore::new(rng.split(), 1 + rng.index(6));
        let terms = TermStore::new(rng.split(), 1 + rng.index(6));
        Self {
            boxes: (boxes.clone(), SpatialIndex::new(boxes), BTreeMap::new()),
            spans: (spans.clone(), IntervalIndex::new(spans), BTreeMap::new()),
            terms: (terms.clone(), Postings::new(terms), BTreeSet::new()),
        }
    }

    pub fn set_faults(&self, per_mille: u64) {
        self.boxes.0.set_faults(per_mille);
        self.spans.0.set_faults(per_mille);
        self.terms.0.set_faults(per_mille);
    }

    pub fn step(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) {
        match rng.index(10) {
            0 | 1 => self.place_box(rng, step, trace),
            2 => self.query_boxes(rng, step, trace),
            3 | 4 => self.place_span(rng, step, trace),
            5 => self.stab(rng, step, trace),
            6 | 7 => self.post(rng, step, trace),
            8 => self.lookup_term(rng, step, trace),
            _ => self.flush_all(step, trace),
        }
    }

    fn place_box(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) {
        let (_, index, model) = &mut self.boxes;
        let id = rng.below(IDS) as u32;
        if let Some(old) = model.get(&id).copied() {
            trace.op(step, format_args!("spatial remove {id} {old:?}"));
            if !settle(index, index.remove(id, &old), trace) {
                return;
            }
            model.remove(&id);
            if rng.chance(1, 3) {
                return;
            }
        }
        let aabb = random_box(rng);
        trace.op(step, format_args!("spatial insert {id} {aabb:?}"));
        if settle(index, index.insert(id, aabb), trace) {
            model.insert(id, aabb);
        }
    }

    fn query_boxes(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) {
        let probe = random_box(rng);
        trace.op(step, format_args!("spatial query {probe:?}"));
        let (_, index, model) = &self.boxes;
        let mut found = Vec::new();
        match index.query(&probe, |id, aabb| found.push((*id, *aabb))) {
            Ok(_) => {
                found.sort_by_key(|(id, _)| *id);
                let expected: Vec<(u32, Aabb)> = model
                    .iter()
                    .filter(|(_, b)| b.intersects(&probe))
                    .map(|(id, b)| (*id, *b))
                    .collect();
                assert_eq!(found, expected, "spatial query {probe:?}");
            }
            Err(fault) => assert_eq!(fault, Fault::Injected),
        }
    }

    fn place_span(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) {
        let (_, index, model) = &mut self.spans;
        let keys: Vec<(i32, u32)> = model.keys().copied().collect();
        if !keys.is_empty() && rng.chance(1, 3) {
            let (lower, id) = *rng.pick(&keys).expect("a pick from a non-empty pool");
            trace.op(step, format_args!("interval remove {id}@{lower}"));
            if settle(index, index.remove(id, lower), trace) {
                model.remove(&(lower, id));
            }
            return;
        }
        let lower = rng.range(0, 1_000) as i32 - 500;
        let upper = lower + rng.below(300) as i32;
        let id = rng.below(IDS) as u32;
        trace.op(step, format_args!("interval insert {id} {lower}..={upper}"));
        let span = Interval::new(lower, upper).expect("ordered bounds");
        if settle(index, index.insert(id, span), trace) {
            model.insert((lower, id), upper);
        }
    }

    fn stab(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) {
        let point = rng.range(0, 1_400) as i32 - 700;
        trace.op(step, format_args!("interval stab {point}"));
        let (_, index, model) = &self.spans;
        let mut found = Vec::new();
        match index.stab(&point, |id, lower, upper| found.push((*lower, *id, *upper))) {
            Ok(_) => {
                let expected: Vec<(i32, u32, i32)> = model
                    .iter()
                    .filter(|((lower, _), upper)| *lower <= point && point <= **upper)
                    .map(|((lower, id), upper)| (*lower, *id, *upper))
                    .collect();
                assert_eq!(found, expected, "stab {point} in (lower, id) order");
            }
            Err(fault) => assert_eq!(fault, Fault::Injected),
        }
    }

    fn post(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) {
        let (_, index, model) = &mut self.terms;
        let doc = rng.below(DOCS);
        let terms: Vec<u16> = (0..rng.range(1, 6))
            .map(|_| rng.below(TERMS) as u16)
            .collect();
        let adding = rng.chance(2, 3);
        trace.op(
            step,
            format_args!(
                "postings {} doc={doc} terms={terms:?}",
                if adding { "add" } else { "remove" }
            ),
        );
        let next = if adding {
            index.add(doc, terms.clone())
        } else {
            index.remove(doc, terms.clone())
        };
        if settle(index, next, trace) {
            for term in terms {
                if adding {
                    model.insert((term, doc));
                } else {
                    model.remove(&(term, doc));
                }
            }
        }
    }

    fn lookup_term(&mut self, rng: &mut Rng, step: usize, trace: &mut Trace) {
        let term = rng.below(TERMS) as u16;
        trace.op(step, format_args!("postings lookup {term}"));
        let (_, index, model) = &self.terms;
        let expected: Vec<u64> = model
            .range((term, 0)..=(term, u64::MAX))
            .map(|(_, d)| *d)
            .collect();
        match index.documents(&term) {
            Ok(docs) => assert_eq!(docs, expected, "documents({term})"),
            Err(fault) => assert_eq!(fault, Fault::Injected),
        }
        match index.document_frequency(&term) {
            Ok(df) => assert_eq!(df, expected.len() as u64, "document_frequency({term})"),
            Err(fault) => assert_eq!(fault, Fault::Injected),
        }
    }

    /// Flushes every index; each flushed index has a cold root and, after
    /// full eviction, answers exactly as before (checked by `check`).
    fn flush_all(&mut self, step: usize, trace: &mut Trace) {
        trace.op(step, "flush every index");
        let flushed = self.boxes.1.flush();
        if settle(&mut self.boxes.1, flushed, trace) {
            assert!(
                self.boxes.2.is_empty() || self.boxes.1.tree().root_handle().is_some(),
                "flushed spatial root is cold"
            );
            self.boxes.0.evict_all();
        }
        let flushed = self.spans.1.flush();
        if settle(&mut self.spans.1, flushed, trace) {
            assert!(
                self.spans.2.is_empty() || self.spans.1.tree().root_handle().is_some(),
                "flushed interval root is cold"
            );
            self.spans.0.evict_all();
        }
        let flushed = self.terms.1.flush();
        if settle(&mut self.terms.1, flushed, trace) {
            assert!(
                self.terms.2.is_empty() || self.terms.1.tree().root_handle().is_some(),
                "flushed postings root is cold"
            );
            self.terms.0.evict_all();
        }
    }

    /// Whole-index equality with the ground truth, faults off.
    pub fn check(&self) {
        let (store, index, model) = &self.boxes;
        store.quiet(|| {
            let mut all = Vec::new();
            index
                .query(
                    &Aabb::new([-(1 << 29); 3], [(1 << 29); 3]).expect("box"),
                    |id, b| all.push((*id, *b)),
                )
                .expect("quiet");
            all.sort_by_key(|(id, _)| *id);
            assert_eq!(
                all,
                model.iter().map(|(id, b)| (*id, *b)).collect::<Vec<_>>(),
                "spatial contents"
            );
            assert_eq!(
                index.tree().summary().count(),
                model.len() as u64,
                "spatial count"
            );
        });
        assert_eq!(store.held_outside_cache(), 0, "spatial reads keep no page");
        let (store, index, model) = &self.spans;
        store.quiet(|| {
            let all: Vec<((i32, u32), i32)> =
                index.tree().iter().map(|e| e.expect("quiet")).collect();
            assert_eq!(
                all,
                model.iter().map(|(k, u)| (*k, *u)).collect::<Vec<_>>(),
                "interval contents"
            );
            let summary = index.tree().summary();
            assert_eq!(
                summary.lowest().copied(),
                model.keys().next().map(|(l, _)| *l),
                "interval lowest bound"
            );
            assert_eq!(
                summary.highest().copied(),
                model.values().max().copied(),
                "interval highest bound"
            );
        });
        let (store, index, model) = &self.terms;
        store.quiet(|| {
            let all: Vec<(u16, u64)> = index.tree().iter().map(|e| e.expect("quiet").0).collect();
            assert_eq!(
                all,
                model.iter().copied().collect::<Vec<_>>(),
                "postings contents"
            );
            assert_eq!(index.len(), model.len(), "postings len");
        });
    }
}
