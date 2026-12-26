//! Retired `Live`/`Cold` head-state split and `Proposal::reusable` must fail to
//! compile, while the paged `EdgeStore` / `impact_with_store` seam compiles.
use std::collections::{BTreeMap, BTreeSet};
use worth_ptree::Crossing;
use worth_signal::{CausalBudget, EdgeDelta, EdgeSeed, EdgeStore, Graph, NoRegions};

#[derive(Default)]
struct TestStore(BTreeMap<u64, BTreeSet<u32>>);

impl EdgeStore<u64, NoRegions> for TestStore {
    type Reader = u32;
    type Error = ();

    fn readers_of_row(&self, key: &u64, each: &mut dyn FnMut(u32)) -> Result<(), ()> {
        if let Some(readers) = self.0.get(key) {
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
            if let EdgeDelta::PutRange { reader, low, high } = *delta {
                for key in low..=high {
                    self.0.entry(key).or_default().insert(reader);
                }
            }
        }
        Ok(())
    }
}

#[test]
fn retired_dual_head_state_and_proposal_fail_to_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/rejected/*.rs");
}

#[test]
fn paged_edge_store_impact_walks_forward_cone() {
    let graph: Graph<u64, u64> = Graph::new();
    let mut store = TestStore::default();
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
    assert!(!impact.truncated);
}
