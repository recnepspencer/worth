//! Conformance with `proofs/lean/WorthSignal/WorthSignal.lean`: parses
//! `pagedConeVector` from the Lean model and replays the exact row, region, and
//! producer deltas through `worth_signal::extend_cone_with_store`.

use std::collections::{BTreeMap, BTreeSet};

use worth_ptree::{Crossing, RegionLaw};
use worth_signal::{extend_cone_with_store, EdgeDelta, EdgeSeed, EdgeStore};

const MODEL: &str = include_str!("../../../../proofs/lean/WorthSignal/WorthSignal.lean");

fn definition(name: &str) -> &'static str {
    let start = MODEL
        .find(&format!("def {name}"))
        .unwrap_or_else(|| panic!("model defines {name}"));
    let body = &MODEL[start..];
    &body[..body.find("\n\n").unwrap_or(body.len())]
}

fn nested_nat_lists(text: &str) -> Vec<Vec<u64>> {
    let body = text.split(":=").nth(1).expect("vector body");
    let mut lists = Vec::new();
    let mut current: Option<Vec<u64>> = None;
    let mut digits = String::new();
    let mut depth = 0usize;
    for ch in body.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        if !digits.is_empty() {
            if let Some(list) = current.as_mut() {
                list.push(digits.parse().expect("nat"));
            }
            digits.clear();
        }
        match ch {
            '[' => {
                depth += 1;
                if depth == 2 {
                    current = Some(Vec::new());
                }
            }
            ']' => {
                if depth == 2 {
                    lists.push(current.take().expect("inner list"));
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    lists
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct TagRegion;

impl RegionLaw for TagRegion {
    type Region = u64;
    type Image = u64;
    type Place = u64;
    type Cover = u64;

    fn place(region: &u64) -> u64 {
        *region
    }

    fn cover(region: &u64) -> u64 {
        *region
    }

    fn join(left: &u64, right: &u64) -> u64 {
        (*left).max(*right)
    }

    fn may_enter(_: &u64, _: &u64) -> bool {
        true
    }

    fn holds(image: &u64, region: &u64) -> bool {
        image == region
    }

    fn crosses(before: Option<&u64>, after: Option<&u64>, region: &u64) -> bool {
        before == Some(region) || after == Some(region)
    }
}

#[derive(Default)]
struct ModelEdgeStore {
    ranges: BTreeSet<(u64, u64, u64)>,
    regions: BTreeSet<(u64, u64, u64)>,
    owners: BTreeMap<u64, u64>,
}

impl EdgeStore<u64, TagRegion> for ModelEdgeStore {
    type Reader = u64;
    type Error = ();

    fn readers_of_row(&self, key: &u64, each: &mut dyn FnMut(u64)) -> Result<(), ()> {
        for &(reader, lo, hi) in &self.ranges {
            if lo <= *key && *key <= hi {
                each(reader);
            }
        }
        Ok(())
    }

    fn readers_of_region(
        &self,
        crossing: &Crossing<TagRegion>,
        each: &mut dyn FnMut(u64),
    ) -> Result<(), ()> {
        for &(reader, _, region) in &self.regions {
            if crossing.crosses(&region) {
                each(reader);
            }
        }
        Ok(())
    }

    fn apply_edge_deltas(&mut self, deltas: &[EdgeDelta<u64, u64, TagRegion>]) -> Result<(), ()> {
        for delta in deltas {
            match delta {
                EdgeDelta::PutRange { reader, low, high } => {
                    self.ranges.insert((*reader, *low, *high));
                }
                EdgeDelta::RemoveRange { reader, low, high } => {
                    self.ranges.remove(&(*reader, *low, *high));
                }
                EdgeDelta::PutRegion {
                    reader,
                    ordinal,
                    region,
                } => {
                    self.regions.insert((*reader, *ordinal, *region));
                }
                EdgeDelta::RemoveRegion {
                    reader,
                    ordinal,
                    region,
                } => {
                    self.regions.remove(&(*reader, *ordinal, *region));
                }
                EdgeDelta::PutProducer { key, producer } => {
                    self.owners.insert(*key, *producer);
                }
                EdgeDelta::RemoveProducer { key } => {
                    self.owners.remove(key);
                }
            }
        }
        Ok(())
    }
}

#[test]
fn paged_edge_store_forward_cone_matches_lean_vector() {
    let expected = nested_nat_lists(definition("pagedConeVector"));
    assert_eq!(expected.len(), 3);

    let mut store = ModelEdgeStore::default();
    let deltas = [
        EdgeDelta::PutRange {
            reader: 1,
            low: 10,
            high: 10,
        },
        EdgeDelta::PutProducer {
            key: 100,
            producer: 1,
        },
        EdgeDelta::PutRegion {
            reader: 2,
            ordinal: 0,
            region: 50,
        },
        EdgeDelta::PutProducer {
            key: 200,
            producer: 2,
        },
        EdgeDelta::PutRange {
            reader: 3,
            low: 200,
            high: 200,
        },
        EdgeDelta::PutProducer {
            key: 300,
            producer: 3,
        },
    ];
    store.apply_edge_deltas(&deltas).expect("apply deltas");

    let output_of = |reader: &u64| -> Result<Option<u64>, ()> {
        Ok(match *reader {
            1 => Some(100),
            2 => Some(200),
            3 => Some(300),
            _ => None,
        })
    };

    let hit_50 = Crossing {
        before: None,
        after: Some(50),
    };
    let queries: [Vec<EdgeSeed<u64, u64, TagRegion>>; 3] = [
        vec![EdgeSeed::Row(10)],
        vec![EdgeSeed::Region(hit_50.clone())],
        vec![EdgeSeed::Row(10), EdgeSeed::Region(hit_50)],
    ];

    let mut observed = Vec::new();
    for seeds in &queries {
        let mut reached = BTreeSet::new();
        extend_cone_with_store(&store, seeds, &mut reached, None, output_of).expect("cone");
        observed.push(reached.into_iter().collect::<Vec<_>>());
    }
    assert_eq!(observed, expected);
}
