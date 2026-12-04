//! Ordered keys of a governed reach set at an exact field snapshot.

use super::{CapturedReadFootprint, SubjectReachCache};
use crate::domain_computation::primary_graph::invariant_projection::read_basis::KeptAnswer;
use std::any::TypeId;
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_relational::facade::{history::CommitId, identity::EntityId, runtime::RelationalRuntime};

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub struct ScopeKeyIndexKey {
    field: (&'static str, Arc<str>, &'static str, TypeId),
    // The original reach allocation is held weakly by the index, so this
    // identity cannot be recycled while the corresponding key is retained.
    base: usize,
}

impl ScopeKeyIndexKey {
    pub fn new(
        field: (&'static str, Arc<str>, &'static str, TypeId),
        base: &Arc<BTreeSet<EntityId>>,
    ) -> Self {
        Self {
            field,
            base: Arc::as_ptr(base) as usize,
        }
    }
}

pub struct ScopeKeyIndex {
    keys: Vec<AspectValue>,
    _base: Weak<BTreeSet<EntityId>>,
    ceilings: Vec<(EntityId, Weak<BTreeSet<EntityId>>)>,
}

impl ScopeKeyIndex {
    pub fn keys(&self) -> &[AspectValue] {
        &self.keys
    }
}

impl SubjectReachCache {
    /// Reuse requires the key fields to hold at this basis and every reach
    /// proof currently established by the governing ceiling.
    pub fn scope_key_index(
        &self,
        key: &ScopeKeyIndexKey,
        ceilings: &[(EntityId, Arc<BTreeSet<EntityId>>)],
        (execution, relational, commit): (
            &ExecutionRequest<'_, '_>,
            &RelationalRuntime,
            Option<CommitId>,
        ),
    ) -> Option<Arc<ScopeKeyIndex>> {
        let kept = self.ordered_keys.probe(key)?;
        let same_ceiling = kept.value.ceilings.len() == ceilings.len()
            && kept
                .value
                .ceilings
                .iter()
                .zip(ceilings)
                .all(|((old, proof), (new, reach))| {
                    old == new && proof.as_ptr() == Arc::as_ptr(reach)
                });
        if !same_ceiling || !kept.holds_at(execution, relational, commit, None) {
            return None;
        }
        if commit != kept.basis {
            self.ordered_keys.advance(key, &kept, commit);
        }
        Some(Arc::clone(&kept.value))
    }

    pub fn keep_scope_key_index(
        &self,
        key: ScopeKeyIndexKey,
        base: &Arc<BTreeSet<EntityId>>,
        ceilings: &[(EntityId, Arc<BTreeSet<EntityId>>)],
        (commit, keys, footprint): (
            Option<CommitId>,
            Vec<AspectValue>,
            Option<CapturedReadFootprint>,
        ),
    ) -> Arc<ScopeKeyIndex> {
        let index = Arc::new(ScopeKeyIndex {
            keys,
            _base: Arc::downgrade(base),
            ceilings: ceilings
                .iter()
                .map(|(judged, proof)| (*judged, Arc::downgrade(proof)))
                .collect(),
        });
        self.ordered_keys.insert(
            key,
            KeptAnswer {
                basis: commit,
                footprint: footprint.map(Arc::new),
                value: Arc::clone(&index),
            },
        );
        index
    }
}
