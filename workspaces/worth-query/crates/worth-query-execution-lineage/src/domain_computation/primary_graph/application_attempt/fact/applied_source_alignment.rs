//! A managed Source read a coupled decision took from its committed basis
//! because Native proved the candidate left it unchanged. The committed
//! observation cannot be compared at a candidate image, so this claim is its
//! candidate support: the coupled owner marks every later append that
//! changes the Source or a Parent read, and the decision's support is equal
//! between two images exactly when no marked append lies between them.
use std::sync::{Arc, Mutex, PoisonError};
use worth_relational::facade::{
    identity::EntityId, mvcc::ManagedIndexParentReadFootprint,
    runtime::RelationalAppliedCandidateReadIdentity as Image,
};

pub struct AppliedSourceAlignment {
    /// The installed managed Source the read probed.
    source: Arc<str>,
    scope: EntityId,
    footprint: ManagedIndexParentReadFootprint,
    rebindable: bool,
    state: Mutex<AlignmentState>,
}

struct AlignmentState {
    /// Applied reads start at their proved image. The authored prefix starts
    /// at its post-own image, once Native has assembled that first stage.
    observed: Option<Image>,
    /// The image right after each later append that changed the read.
    changed: Vec<Image>,
}

impl AlignmentState {
    fn unchanged_between(&self, earlier: &Image, image: &Image) -> bool {
        self.observed
            .as_ref()
            .is_some_and(|observed| image.includes_assembly_prefix(observed))
            && !self.changed.iter().any(|at| {
                image.includes_assembly_prefix(at) && !earlier.includes_assembly_prefix(at)
            })
    }
}

impl AppliedSourceAlignment {
    pub fn new(
        source: &str,
        scope: EntityId,
        footprint: ManagedIndexParentReadFootprint,
        observed: Option<Image>,
    ) -> Self {
        Self {
            source: Arc::from(source),
            scope,
            footprint,
            rebindable: observed.is_none(),
            state: Mutex::new(AlignmentState {
                observed,
                changed: Vec::new(),
            }),
        }
    }
    /// Starts a Native assembly round for the authored prefix. Marks from an
    /// abandoned round say nothing about the replacement candidate.
    pub fn replace_authored_prefix(&self, after_own: &Image) -> bool {
        if !self.rebindable {
            return false;
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.observed = Some(after_own.clone());
        state.changed.clear();
        true
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn scope(&self) -> EntityId {
        self.scope
    }
    pub fn footprint(&self) -> &ManagedIndexParentReadFootprint {
        &self.footprint
    }
    /// The append that produced image `at` changed the Source or a Parent read.
    pub fn mark_changed(&self, at: &Image) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.changed.contains(at) {
            state.changed.push(at.clone());
        }
    }
    /// Whether no marked append lies after `earlier` and at or before `image`.
    /// An image that does not extend the read's own candidate proves nothing.
    pub(super) fn unchanged_at(&self, image: &Image) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .observed
            .as_ref()
            .is_some_and(|observed| state.unchanged_between(observed, image))
    }

    pub fn unchanged_between(&self, earlier: &Image, image: &Image) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unchanged_between(earlier, image)
    }
}
