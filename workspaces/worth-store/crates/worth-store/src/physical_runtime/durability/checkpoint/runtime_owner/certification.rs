use super::PhysicalCheckpointRuntimeOwner;

impl PhysicalCheckpointRuntimeOwner {
    pub(in crate::physical_runtime) fn certification_fail_next_admission(&self) {
        self.capture.fail_next_admission();
    }
}
