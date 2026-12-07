/// Sealed evidence of one dispatch-bound append, synchronization, and WAL
/// frontier settlement. Only the maintenance executor constructs this value.
pub(in crate::physical_runtime) struct DurableMaintenanceReceipt {
    payload_digest: [u8; 32],
    interval: (u64, u64, u64, u64, u64, u64),
    #[cfg(feature = "certification-test-authority")]
    frame_digests: Option<([u8; 32], [u8; 32])>,
}

impl DurableMaintenanceReceipt {
    pub(super) fn completed(
        payload_digest: [u8; 32],
        interval: (u64, u64, u64, u64, u64, u64),
        #[cfg(feature = "certification-test-authority")] frame_digests: Option<(
            [u8; 32],
            [u8; 32],
        )>,
        // Construction requires the completed barrier; the receipt itself
        // carries only the settled identities.
        _synchronization: crate::physical_runtime::CompletedPhysicalWalBarrier,
    ) -> Self {
        Self {
            payload_digest,
            interval,
            #[cfg(feature = "certification-test-authority")]
            frame_digests,
        }
    }
    pub(in crate::physical_runtime) const fn payload_digest(&self) -> [u8; 32] {
        self.payload_digest
    }
    /// Segment, generation, LSN start/end, append offset, append byte count.
    pub(in crate::physical_runtime) const fn interval(&self) -> (u64, u64, u64, u64, u64, u64) {
        self.interval
    }
    /// The sealed frame's declared identity digest and its frame digest
    /// (`WalFrameV1Header::frame_digest`) after synchronization.
    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) const fn frame_digests(&self) -> Option<([u8; 32], [u8; 32])> {
        self.frame_digests
    }
}
