impl crate::physical_runtime::instance::PhysicalStoreWorkRuntime {
    /// Applies the health revocation a settlement carried, if any. A
    /// projection fact whose artifact proved absent or damaged settles as a
    /// no-effect outcome; it revokes health only through that revocation.
    pub(in crate::physical_runtime) fn consume_settlement_revocation(
        &self,
        revocation: Option<crate::physical_runtime::PhysicalWorkHealthRevocation>,
    ) {
        if let Some(revocation) = revocation {
            self.health.consume_physical_revocation(revocation);
        }
    }
}
