#[test]
fn equal_representations_keep_distinct_identity_meanings() {
    let artifact = worth_foundational_identities::facade::BoundaryArtifactId::new(7);
    let handle = worth_foundational_identities::facade::BoundaryHandle::new(7);
    let basis = worth_foundational_identities::facade::EquivalenceBasisId::new(7);
    let epoch = worth_foundational_identities::facade::BoundaryEpoch::new(7);
    let digest = worth_foundational_identities::facade::CanonicalDigestId::new([7; 32]);

    assert_eq!(artifact.get(), 7);
    assert_eq!(handle.get(), 7);
    assert_eq!(basis.get(), 7);
    assert_eq!(epoch.get(), 7);
    assert_eq!(digest.bytes(), &[7; 32]);
}
