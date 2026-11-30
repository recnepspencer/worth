//! A sealed-page repack: one segment generation file whose live records move
//! to fresh pages while its pages leave segment membership.
use super::{PreparedPhysicalMutation, PreparedRewriteAnchor};

/// The sealed segment generation file a repack vacates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::physical_runtime) struct SealedGeneration {
    pub(in crate::physical_runtime) segment: u64,
    pub(in crate::physical_runtime) generation: u64,
}

impl PreparedPhysicalMutation {
    /// Marks a repack of `target` prepared against root `source_root_generation`:
    /// any other root at planning time refuses, as for every rewrite.
    pub(in crate::physical_runtime::record_serving) fn mark_sealed_page_repack(
        mut self,
        source_root_generation: u64,
        target: SealedGeneration,
    ) -> Self {
        self.selected_segment_rewrite = true;
        self.rewrite_pages = 1;
        self.source_root_generation = source_root_generation;
        self.rewrite_anchor = Some(PreparedRewriteAnchor::SealedRepack(target));
        self
    }

    pub(in crate::physical_runtime) const fn sealed_page_repack(&self) -> Option<SealedGeneration> {
        match self.rewrite_anchor {
            Some(PreparedRewriteAnchor::SealedRepack(target)) => Some(target),
            _ => None,
        }
    }
}
