use std::marker::PhantomData;
use std::sync::{Arc, LazyLock};

use crate::aspects::structs::CanonicalFieldPath;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectionMask;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MutationMask;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiagnosticMask;

/// A mask's sorted, deduplicated paths are immutable once built and shared
/// by every clone and every locator derived from the mask.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AspectMask<Mode> {
    paths: Arc<[CanonicalFieldPath]>,
    mode: PhantomData<Mode>,
}

impl<Mode> AspectMask<Mode> {
    pub fn owned_retained_bytes(&self) -> usize {
        mask_paths_retained_bytes(&self.paths)
    }

    pub fn new(paths: impl IntoIterator<Item = CanonicalFieldPath>) -> Self {
        let mut paths: Vec<_> = paths.into_iter().collect();
        paths.sort_unstable();
        paths.dedup();
        Self {
            paths: if paths.is_empty() {
                no_paths()
            } else {
                Arc::from(paths)
            },
            mode: PhantomData,
        }
    }

    pub fn whole_aspect() -> Self {
        Self {
            paths: no_paths(),
            mode: PhantomData,
        }
    }

    pub fn paths(&self) -> &[CanonicalFieldPath] {
        &self.paths
    }

    pub(crate) fn shared_paths(&self) -> &Arc<[CanonicalFieldPath]> {
        &self.paths
    }

    pub fn is_whole_aspect(&self) -> bool {
        self.paths.is_empty()
    }
}

/// The one empty path slice every whole-aspect mask shares.
fn no_paths() -> Arc<[CanonicalFieldPath]> {
    static NO_PATHS: LazyLock<Arc<[CanonicalFieldPath]>> = LazyLock::new(|| Arc::from([]));
    Arc::clone(&NO_PATHS)
}

pub(crate) fn mask_paths_retained_bytes(paths: &Arc<[CanonicalFieldPath]>) -> usize {
    paths.iter().fold(
        crate::allocation_layout::live_arc_slice_bytes::<CanonicalFieldPath>(paths.len()),
        |bytes, path| bytes.saturating_add(path.owned_retained_bytes()),
    )
}
