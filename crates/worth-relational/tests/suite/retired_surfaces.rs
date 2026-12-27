//! The retired `Live`/`Cold` head-state split fails to compile and the crate
//! no longer holds the private speculation path `Proposal` was, while the
//! paged `EdgeStore` / `impact_with_store` seam compiles.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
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
fn retired_dual_head_state_fails_to_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/rejected/*.rs");
}

fn sources(directory: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, into);
        } else {
            into.push(path);
        }
    }
}

/// `Proposal` was private to the crate, so no code outside could ever name
/// it: only the crate's own sources show that it went with its owner.
#[test]
fn the_private_proposal_path_left_with_its_owner() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // Each retired module: its parent, which still stands, and its name.
    for (parent, name) in [("derived/wave", "proposal"), ("commit/settle", "ranked")] {
        let owner = std::fs::read_to_string(src.join(parent).with_extension("rs")).unwrap();
        let declared = |line: &str| line.trim_end().ends_with(&format!("mod {name};"));
        assert!(!owner.lines().any(declared), "{parent}.rs declares {name}");
        let file = src.join(parent).join(name).with_extension("rs");
        assert!(!file.exists(), "{} stands", file.display());
    }
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(files.len() > 100, "the crate's sources were not found");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let declares = |line: &str| {
            let mut words = line.split(|c: char| !c.is_alphanumeric() && c != '_');
            words.any(|word| ["struct", "enum", "type"].contains(&word))
                && line
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|w| w == "Proposal")
        };
        assert!(!text.lines().any(declares), "{}", file.display());
    }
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
