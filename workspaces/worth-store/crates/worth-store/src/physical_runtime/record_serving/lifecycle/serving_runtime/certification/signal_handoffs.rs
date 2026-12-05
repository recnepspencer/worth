use super::super::ServingPhysicalRuntime;

impl ServingPhysicalRuntime {
    /// Commands handed to the physical Signal worker through its route
    /// mailboxes since the runtime opened (admissions, revalidations,
    /// synchronous settlements, observations, releases).
    pub fn certification_physical_signal_route_commands(&self) -> u64 {
        self.parts
            .work_runtime
            .signal
            .route_commands_for_certification()
    }
}
