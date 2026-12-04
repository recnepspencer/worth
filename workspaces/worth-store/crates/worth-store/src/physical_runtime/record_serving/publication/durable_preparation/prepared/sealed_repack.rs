//! A sealed-page repack: one segment generation file whose live records move
//! to fresh pages while its pages leave segment membership.
use super::PreparedPhysicalMutation;
pub(in crate::physical_runtime) use crate::physical_runtime::record_serving::publication::SealedRepackSource;

/// The sealed segment generation file a repack vacates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::physical_runtime) struct SealedGeneration {
    pub(in crate::physical_runtime) segment: u64,
    pub(in crate::physical_runtime) generation: u64,
}

impl PreparedPhysicalMutation {
    /// Marks a repack planned from `source`, whose scan was read under the
    /// current root: any other root at planning time refuses, as for every
    /// rewrite, and the same root plans from the carried scan.
    pub(in crate::physical_runtime::record_serving) fn mark_sealed_page_repack(
        mut self,
        source: SealedRepackSource,
    ) -> Self {
        self.selected_segment_rewrite = true;
        self.rewrite_pages = 1;
        self.source_root_generation = source.root_generation();
        self.sealed_repack = Some(Box::new(source));
        self
    }

    pub(in crate::physical_runtime) fn sealed_page_repack(&self) -> Option<&SealedRepackSource> {
        self.sealed_repack.as_deref()
    }
}
