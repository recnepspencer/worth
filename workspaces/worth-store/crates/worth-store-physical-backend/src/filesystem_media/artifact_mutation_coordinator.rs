use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

use super::mutation_ownership::{CoordinatedNamespaceMutation, MutationAuthority};

#[derive(Debug, Default)]
pub(super) struct ArtifactMutationCoordinator {
    state: Mutex<ArtifactReservationState>,
    changed: Condvar,
    #[cfg(test)]
    waiting_reservations: Mutex<usize>,
}

#[derive(Debug, Default)]
struct ArtifactReservationState {
    active_paths: HashSet<String>,
    closing: bool,
}

#[derive(Debug)]
pub(super) struct ArtifactPathReservation {
    coordinator: Arc<ArtifactMutationCoordinator>,
    paths: Vec<String>,
}

#[derive(Debug)]
pub(super) struct CoordinatedArtifactMutation<'owner> {
    _ownership: MutationAuthority<'owner>,
    paths: ArtifactPathReservation,
}

#[derive(Debug)]
pub(super) struct CoordinatedArtifactNamespaceMutation<'owner> {
    namespace: CoordinatedNamespaceMutation<'owner>,
    paths: ArtifactPathReservation,
}

impl ArtifactMutationCoordinator {
    fn reserve(self: &Arc<Self>, mut paths: Vec<String>) -> Option<ArtifactPathReservation> {
        paths.sort_unstable();
        paths.dedup();
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        #[cfg(test)]
        if paths.iter().any(|path| state.active_paths.contains(path)) {
            *self
                .waiting_reservations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
            self.changed.notify_all();
        }
        while !state.closing && paths.iter().any(|path| state.active_paths.contains(path)) {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        #[cfg(test)]
        {
            let mut waiting = self
                .waiting_reservations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if *waiting != 0 {
                *waiting -= 1;
            }
        }
        if state.closing {
            return None;
        }
        state.active_paths.extend(paths.iter().cloned());
        Some(ArtifactPathReservation {
            coordinator: Arc::clone(self),
            paths,
        })
    }

    pub(super) fn stop_reserving(&self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .closing = true;
        self.changed.notify_all();
    }

    #[cfg(test)]
    pub(super) fn wait_until_contended(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            let waiting = *self
                .waiting_reservations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if waiting != 0 {
                return;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    pub(super) fn coordinate<'owner>(
        self: &Arc<Self>,
        ownership: MutationAuthority<'owner>,
        paths: Vec<String>,
    ) -> Option<CoordinatedArtifactMutation<'owner>> {
        Some(CoordinatedArtifactMutation {
            _ownership: ownership,
            paths: self.reserve(paths)?,
        })
    }

    pub(super) fn coordinate_namespace<'owner>(
        self: &Arc<Self>,
        namespace: CoordinatedNamespaceMutation<'owner>,
        paths: Vec<String>,
    ) -> Option<CoordinatedArtifactNamespaceMutation<'owner>> {
        Some(CoordinatedArtifactNamespaceMutation {
            namespace,
            paths: self.reserve(paths)?,
        })
    }
}

impl CoordinatedArtifactMutation<'_> {
    /// The reserved coordination keys, sorted and deduplicated.
    pub(super) fn paths(&self) -> &[String] {
        &self.paths.paths
    }
}

impl<'owner> CoordinatedArtifactNamespaceMutation<'owner> {
    /// The reserved coordination keys, sorted and deduplicated.
    pub(super) fn paths(&self) -> &[String] {
        &self.paths.paths
    }

    pub(super) fn release_namespace(self) -> ArtifactPathReservation {
        let Self { namespace, paths } = self;
        drop(namespace);
        paths
    }
}

impl Drop for ArtifactPathReservation {
    fn drop(&mut self) {
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for path in &self.paths {
            state.active_paths.remove(path);
        }
        self.coordinator.changed.notify_all();
    }
}
