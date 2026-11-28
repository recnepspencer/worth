use std::sync::Arc;

pub(super) fn conditional_source_projection(
    identity: &crate::snapshot::TruthSnapshotIdentity,
) -> Arc<str> {
    let digest = crate::canonical_digest::canonical_digest(&identity.canonical_label());
    Arc::from(digest.for_domain("bridge-conditional-source"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn projection_width_is_independent_of_snapshot_label_width() {
        let short = crate::truth_identity_fixtures::truth_snapshot_fixture("a");
        let long = crate::truth_identity_fixtures::truth_snapshot_fixture("a-much-longer-snapshot");
        let short = super::conditional_source_projection(&short);
        let long = super::conditional_source_projection(&long);

        assert_eq!(short.len(), long.len());
        assert_ne!(short, long);
    }
}
