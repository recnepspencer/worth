//! Compiling positive control for [`worth_signal::Graph::impact_with_store`]
//! and [`worth_signal::EdgeStore`].
use std::collections::{BTreeMap, BTreeSet};
use worth_ptree::Crossing;
use worth_signal::{CausalBudget, EdgeDelta, EdgeSeed, EdgeStore, Graph, NoRegions};

#[derive(Default)]
struct MemoryEdgeStore {
    rows: BTreeMap<u64, BTreeSet<u32>>,
    owners: BTreeMap<u64, u32>,
}

impl EdgeStore<u64, NoRegions> for MemoryEdgeStore {
    type Reader = u32;
    type Error = ();

    fn readers_of_row(&self, key: &u64, each: &mut dyn FnMut(u32)) -> Result<(), ()> {
        if let Some(readers) = self.rows.get(key) {
            for &reader in readers {
                each(reader);
            }
        }
        Ok(())
    }

    fn readers_of_region(
        &self,
        _crossing: &Crossing<NoRegions>,
        _each: &mut dyn FnMut(u32),
    ) -> Result<(), ()> {
        Ok(())
    }

    fn apply_edge_deltas(&mut self, deltas: &[EdgeDelta<u64, u32, NoRegions>]) -> Result<(), ()> {
        for delta in deltas {
            match *delta {
                EdgeDelta::PutRange { reader, low, high } => {
                    for k in low..=high {
                        self.rows.entry(k).or_default().insert(reader);
                    }
                }
                EdgeDelta::RemoveRange { reader, low, high } => {
                    for k in low..=high {
                        if let Some(set) = self.rows.get_mut(&k) {
                            set.remove(&reader);
                        }
                    }
                }
                EdgeDelta::PutProducer { key, producer } => {
                    self.owners.insert(key, producer);
                }
                EdgeDelta::RemoveProducer { key } => {
                    self.owners.remove(&key);
                }
                EdgeDelta::PutRegion { .. } | EdgeDelta::RemoveRegion { .. } => {}
            }
        }
        Ok(())
    }
}

fn main() {
    let graph: Graph<u64, u64> = Graph::new();
    let mut store = MemoryEdgeStore::default();
    store
        .apply_edge_deltas(&[
            EdgeDelta::PutRange {
                reader: 1,
                low: 10,
                high: 10,
            },
            EdgeDelta::PutRange {
                reader: 2,
                low: 20,
                high: 20,
            },
        ])
        .unwrap();
    let impact = graph
        .impact_with_store(
            &store,
            &[EdgeSeed::Row(10)],
            CausalBudget {
                max_depth: 4,
                max_nodes: 16,
            },
            |&reader| Ok((reader == 1).then_some(20)),
        )
        .unwrap();
    assert_eq!(impact.readers, vec![(1, 1), (2, 2)]);
}
