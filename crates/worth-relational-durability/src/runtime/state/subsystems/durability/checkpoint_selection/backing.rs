use super::*;

impl Default for RelationalCheckpointManifestSelection {
    fn default() -> Self {
        Self {
            selected: contracts::ThreadSafeArc::new(Mutex::<CheckpointSelectionState>::default()),
        }
    }
}
