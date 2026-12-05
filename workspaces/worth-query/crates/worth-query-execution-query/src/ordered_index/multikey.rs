//! Multi-key (posting-list) managed-index adapter and quantized integer BM25
//! top-k provider (`Issue #610`, governed by `specs/quint/managed_multikey_index/`
//! and `proofs/lean/managed_multikey_index/`).
use std::{ops::Bound, sync::Arc};

use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{
    probe_and, probe_exact, probe_or, probe_range, top_k_bm25, Bm25CorpusStats,
    MultikeyPostingIndex,
};

use crate::facade::primary_graph::{
    WorthQueryManagedIndexCandidateWriter, WorthQueryManagedIndexControl,
    WorthQueryManagedIndexNodeId, WorthQueryManagedIndexNodeWriter, WorthQueryManagedIndexNodes,
    WorthQueryManagedIndexProbeValue, WorthQueryManagedIndexProvider,
    WorthQueryManagedIndexProviderStop, WorthQueryManagedIndexSourceChange,
    WorthQueryManagedIndexSourceRow, WorthQueryManagedIndexSourceRows,
};

type StableRowKey = (Option<EntityId>, usize);

/// Emitted `(key, tf)` postings and document length for one genuine Source row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryMultikeyRowEmission<K> {
    pub postings: Vec<(K, u64)>,
    pub doc_len: u64,
}

/// Probe mode executed over a multi-key posting-list index.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryMultikeyProbe<K> {
    Exact(K),
    And(Vec<K>),
    Or(Vec<K>),
    Range {
        start: Bound<K>,
        end: Bound<K>,
    },
    /// Rank by BM25 score descending with stable source-row keys for ties.
    /// The parent query uses this rank as its root ordering.
    TopK {
        keys: Vec<K>,
        k: usize,
    },
}

/// Pure metered domain contract for a 1->N multi-key (posting-list) managed
/// index with exact/AND/OR/range probes and quantized BM25 top-k ranking.
pub trait WorthQueryMultikeyIndexDomain<S, I>: Send + Sync + 'static
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    type Key: Ord + Clone + serde::Serialize + serde::de::DeserializeOwned + Send + Sync + 'static;
    type Denial: Copy + Eq + std::error::Error + Send + Sync + 'static;
    const IDENTITY: &'static str;
    const VERSION: u32;

    /// Emits raw `(key, tf)` postings and `doc_len` for one genuine source row.
    /// The framework canonicalizes emissions (sorted unique keys, duplicate tf
    /// summed, zero-tf dropped) and derives incremental retractions from
    /// re-emitting `before` rows.
    fn emit_row_postings(
        &self,
        row: WorthQueryManagedIndexSourceRow<'_, S, I>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<
        WorthQueryMultikeyRowEmission<Self::Key>,
        WorthQueryManagedIndexProviderStop<Self::Denial>,
    >;

    /// Extracts a structured posting/top-k probe from the declared probe value.
    fn extract_probe(
        &self,
        probe: &WorthQueryManagedIndexProbeValue<S, I>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<WorthQueryMultikeyProbe<Self::Key>, WorthQueryManagedIndexProviderStop<Self::Denial>>;
}

/// Root node storing the maintained block-partitioned posting-list index.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryMultikeyRootNode<K: Ord + Clone> {
    index: Arc<MultikeyPostingIndex<K, StableRowKey>>,
}

/// Standard checked multi-key (posting-list) managed-index provider.
///
/// Wraps a [`WorthQueryMultikeyIndexDomain`] into a full
/// [`WorthQueryManagedIndexProvider`] with framework-canonicalized 1->N
/// posting maintenance (`emit(before_row)` retraction + `emit(after_row)`
/// insertion), exact/AND/OR/range probes, and branch-and-bound quantized BM25
/// top-k candidate selection.
pub struct WorthQueryMultikeyIndexAdapter<D> {
    domain: D,
}

impl<D> WorthQueryMultikeyIndexAdapter<D> {
    pub const fn new(domain: D) -> Self {
        Self { domain }
    }

    pub const fn domain(&self) -> &D {
        &self.domain
    }
}

impl<S, I, D> WorthQueryManagedIndexProvider<S, I> for WorthQueryMultikeyIndexAdapter<D>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    D: WorthQueryMultikeyIndexDomain<S, I>,
{
    type Node = WorthQueryMultikeyRootNode<D::Key>;
    type Summary = Bm25CorpusStats;
    type Denial = D::Denial;
    const IDENTITY: &'static str = D::IDENTITY;
    const VERSION: u32 = D::VERSION;
    const CHECKPOINTED: bool = true;

    fn checkpoint_root(
        &self,
        root: Option<&Self::Node>,
        position: &worth_relational::facade::runtime::ManagedIndexCheckpointPosition,
    ) -> Result<Option<Vec<u8>>, String> {
        use worth_relational::facade::indexes::{
            seal_persisted_pages, PersistedMultikeyIndexStamp,
        };

        let stamp = PersistedMultikeyIndexStamp {
            basis_version: position.version,
            branch_incarnation: position.branch_incarnation,
            branch_lineage: position.branch_lineage,
            domain_identity: D::IDENTITY.into(),
            domain_version: D::VERSION,
        };
        let empty;
        let index = if let Some(root) = root {
            root.index.as_ref()
        } else {
            empty = MultikeyPostingIndex::new();
            &empty
        };
        let payload = seal_persisted_pages(index, stamp)?;
        rmp_serde::to_vec(&payload)
            .map(Some)
            .map_err(|cause| cause.to_string())
    }

    fn readmit_root(
        &self,
        artifact: &worth_relational::facade::runtime::ManagedIndexCheckpointArtifact,
    ) -> Option<Self::Node> {
        use worth_relational::facade::indexes::{
            reopen_persisted_pages, AuthorityReopenContext, PersistedIndexReopenOutcome,
        };
        let position = &artifact.position;
        let authority = AuthorityReopenContext {
            expected_incarnation: position.branch_incarnation,
            expected_lineage: position.branch_lineage,
            expected_domain_identity: D::IDENTITY.into(),
            expected_domain_version: D::VERSION,
            authoritative_data_basis: position.version,
        };
        let persisted = rmp_serde::from_slice(&artifact.contents.postings).ok()?;
        match reopen_persisted_pages(&authority, Some(&persisted), &[]) {
            PersistedIndexReopenOutcome::Ready(index) => Some(WorthQueryMultikeyRootNode {
                index: Arc::new(index),
            }),
            PersistedIndexReopenOutcome::Rebuilding => None,
        }
    }

    fn node_capacity(
        &self,
        _source_count: usize,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<usize, WorthQueryManagedIndexProviderStop<Self::Denial>> {
        control.checkpoint(1)?;
        Ok(1)
    }

    fn build(
        &self,
        sources: &WorthQueryManagedIndexSourceRows<'_, S, I>,
        nodes: &mut WorthQueryManagedIndexNodeWriter<'_, Self::Node>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<
        Option<WorthQueryManagedIndexNodeId>,
        WorthQueryManagedIndexProviderStop<Self::Denial>,
    > {
        if sources.is_empty() {
            return Ok(None);
        }
        let mut index = MultikeyPostingIndex::<D::Key, StableRowKey>::new();
        for slot in sources.slots() {
            let slot = slot?;
            control.checkpoint(1)?;
            let row = sources.get(slot)?;
            let emitted = self.domain.emit_row_postings(row, control)?;
            index.apply_row_delta(
                slot.stable_key(),
                None,
                Some((&emitted.postings, emitted.doc_len)),
            );
        }
        let root_id = nodes.push(WorthQueryMultikeyRootNode {
            index: Arc::new(index),
        })?;
        Ok(Some(root_id))
    }

    fn query(
        &self,
        sources: &WorthQueryManagedIndexSourceRows<'_, S, I>,
        nodes: &WorthQueryManagedIndexNodes<Self::Node>,
        probe: &WorthQueryManagedIndexProbeValue<S, I>,
        candidates: &mut WorthQueryManagedIndexCandidateWriter<'_>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<(), WorthQueryManagedIndexProviderStop<Self::Denial>> {
        let parsed = self.domain.extract_probe(probe, control)?;
        let Some(root_id) = nodes.root() else {
            return Ok(());
        };
        let root = nodes.get(root_id, control)?;
        let owner = sources.image().owner;
        let source_slot = |key| {
            crate::facade::primary_graph::WorthQueryManagedIndexSourceSlot::from_stable_key(
                owner, key,
            )
        };
        let matched: Vec<StableRowKey> = match parsed {
            WorthQueryMultikeyProbe::Exact(key) => probe_exact(&root.index, &key),
            WorthQueryMultikeyProbe::And(keys) => probe_and(&root.index, &keys),
            WorthQueryMultikeyProbe::Or(keys) => probe_or(&root.index, &keys),
            WorthQueryMultikeyProbe::Range { start, end } => {
                probe_range(&root.index, start.as_ref(), end.as_ref())
            }
            WorthQueryMultikeyProbe::TopK { keys, k } => {
                let ranked = top_k_bm25(&root.index, &keys, k, |units| control.checkpoint(units))?;
                candidates.emit_bm25(ranked.hits.into_iter().map(|hit| source_slot(hit.row_id)))?;
                return Ok(());
            }
        };
        for key in matched {
            control.checkpoint(1)?;
            candidates.emit(source_slot(key))?;
        }
        Ok(())
    }

    fn update(
        &self,
        before: &WorthQueryManagedIndexSourceRows<'_, S, I>,
        after: &WorthQueryManagedIndexSourceRows<'_, S, I>,
        changes: &[WorthQueryManagedIndexSourceChange],
        root: Option<WorthQueryManagedIndexNodeId>,
        nodes: &mut WorthQueryManagedIndexNodeWriter<'_, Self::Node>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<
        Option<WorthQueryManagedIndexNodeId>,
        WorthQueryManagedIndexProviderStop<Self::Denial>,
    > {
        if after.is_empty() {
            if let Some(root) = root {
                nodes.remove(root)?;
            }
            return Ok(None);
        }
        let mut index = match root {
            Some(id) => nodes.get(id)?.index.edit(),
            None => MultikeyPostingIndex::new(),
        };
        for change in changes {
            control.checkpoint(1)?;
            let before_emitted = match change.before() {
                Some(slot) => Some((
                    slot.stable_key(),
                    self.domain
                        .emit_row_postings(before.get(slot)?, control)?
                        .postings,
                )),
                None => None,
            };
            let after_emitted = match change.after() {
                Some(slot) => Some((
                    slot.stable_key(),
                    self.domain.emit_row_postings(after.get(slot)?, control)?,
                )),
                None => None,
            };
            match (before_emitted, after_emitted) {
                (Some((bk, bp)), Some((ak, ae))) if bk == ak => {
                    index.apply_row_delta(ak, Some(&bp), Some((&ae.postings, ae.doc_len)));
                }
                (before_opt, after_opt) => {
                    if let Some((bk, bp)) = before_opt {
                        index.apply_row_delta(bk, Some(&bp), None);
                    }
                    if let Some((ak, ae)) = after_opt {
                        index.apply_row_delta(ak, None, Some((&ae.postings, ae.doc_len)));
                    }
                }
            }
        }
        let next_node = WorthQueryMultikeyRootNode {
            index: Arc::new(index),
        };
        match root {
            Some(id) => {
                nodes.replace(id, next_node)?;
                Ok(Some(id))
            }
            None => Ok(Some(nodes.push(next_node)?)),
        }
    }
}
