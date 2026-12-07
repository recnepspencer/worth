//! A court provider can seal a damaged posting body under an intact Store frame.
use crate::ordered_index_adapter::{
    ranked_titles::{RankedTitles, TitleTerms},
    schema::DaymarkSchema,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_host::facade::{ordered_index::*, primary_graph::*};

pub(in crate::ordered_index_adapter) struct CheckpointTitles {
    adapter: WorthQueryMultikeyIndexAdapter<TitleTerms>,
    damage: Option<Arc<AtomicBool>>,
}

impl CheckpointTitles {
    pub(in crate::ordered_index_adapter) fn new(
        emissions: Option<Arc<AtomicUsize>>,
        damage: Option<Arc<AtomicBool>>,
        trigrams: bool,
    ) -> Self {
        Self {
            adapter: WorthQueryMultikeyIndexAdapter::new(TitleTerms {
                emissions,
                trigrams,
            }),
            damage,
        }
    }
}

impl WorthQueryManagedIndexProvider<DaymarkSchema, RankedTitles> for CheckpointTitles {
    type Node = WorthQueryMultikeyRootNode<String>;
    type Summary = Bm25CorpusStats;
    type Denial = std::convert::Infallible;
    const IDENTITY: &'static str =
        <WorthQueryMultikeyIndexAdapter<TitleTerms> as WorthQueryManagedIndexProvider<
            DaymarkSchema,
            RankedTitles,
        >>::IDENTITY;
    const VERSION: u32 =
        <WorthQueryMultikeyIndexAdapter<TitleTerms> as WorthQueryManagedIndexProvider<
            DaymarkSchema,
            RankedTitles,
        >>::VERSION;
    const CHECKPOINTED: bool = true;

    fn checkpoint_root(
        &self,
        root: Option<&Self::Node>,
        position: &ManagedIndexCheckpointPosition,
    ) -> Result<Option<Vec<u8>>, String> {
        let mut bytes = self.adapter.checkpoint_root(root, position)?;
        if self
            .damage
            .as_ref()
            .is_some_and(|flag| flag.swap(false, Ordering::Relaxed))
            && let Some(last) = bytes.as_mut().and_then(|bytes| bytes.last_mut())
        {
            *last ^= 1;
        }
        Ok(bytes)
    }

    fn readmit_root(&self, artifact: &ManagedIndexCheckpointArtifact) -> Option<Self::Node> {
        self.adapter.readmit_root(artifact)
    }

    fn node_capacity(
        &self,
        count: usize,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<usize, WorthQueryManagedIndexProviderStop<Self::Denial>> {
        self.adapter.node_capacity(count, control)
    }

    fn build(
        &self,
        sources: &WorthQueryManagedIndexSourceRows<'_, DaymarkSchema, RankedTitles>,
        nodes: &mut WorthQueryManagedIndexNodeWriter<'_, Self::Node>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<
        Option<WorthQueryManagedIndexNodeId>,
        WorthQueryManagedIndexProviderStop<Self::Denial>,
    > {
        self.adapter.build(sources, nodes, control)
    }

    fn query(
        &self,
        sources: &WorthQueryManagedIndexSourceRows<'_, DaymarkSchema, RankedTitles>,
        nodes: &WorthQueryManagedIndexNodes<Self::Node>,
        probe: &String,
        candidates: &mut WorthQueryManagedIndexCandidateWriter<'_>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<(), WorthQueryManagedIndexProviderStop<Self::Denial>> {
        self.adapter
            .query(sources, nodes, probe, candidates, control)
    }

    fn update(
        &self,
        before: &WorthQueryManagedIndexSourceRows<'_, DaymarkSchema, RankedTitles>,
        after: &WorthQueryManagedIndexSourceRows<'_, DaymarkSchema, RankedTitles>,
        changes: &[WorthQueryManagedIndexSourceChange],
        root: Option<WorthQueryManagedIndexNodeId>,
        nodes: &mut WorthQueryManagedIndexNodeWriter<'_, Self::Node>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<
        Option<WorthQueryManagedIndexNodeId>,
        WorthQueryManagedIndexProviderStop<Self::Denial>,
    > {
        self.adapter
            .update(before, after, changes, root, nodes, control)
    }
}
