//! Indexed prefixes of settled workspace adoptions, rebuilt from the journal.
use crate::identity::ProductBranchIncarnation;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Default)]
pub(super) struct WorkspacePublicationLineage {
    serving_chain: Option<usize>,
    chain_by_gesture: HashMap<u64, usize>,
    predecessors: Vec<BTreeMap<u64, u64>>,
}

impl WorkspacePublicationLineage {
    pub(super) fn select(
        &mut self,
        selected: ProductBranchIncarnation,
        predecessor: Option<(ProductBranchIncarnation, u64)>,
    ) {
        let Some((predecessor, generation)) = predecessor else {
            self.serving_chain = None;
            self.chain_by_gesture.remove(&selected.ordinal());
            return;
        };
        let chain = *self.serving_chain.get_or_insert_with(|| {
            let index = self.predecessors.len();
            self.predecessors.push(BTreeMap::new());
            index
        });
        self.predecessors[chain].insert(predecessor.ordinal(), generation);
        self.chain_by_gesture.insert(selected.ordinal(), chain);
    }

    /// Every workspace adoption selects a fork with a higher incarnation
    /// ordinal than its parent. The parent therefore names a prefix of its
    /// chain, even after later adoptions extend it. Lookup is logarithmic in
    /// the chain length and requires no ancestry walk.
    pub(super) fn covers(&self, parent: u64, source: u64, generation: u64) -> bool {
        source < parent
            && self
                .chain_by_gesture
                .get(&parent)
                .and_then(|chain| self.predecessors[*chain].get(&source))
                .is_some_and(|final_generation| generation <= *final_generation)
    }
}
