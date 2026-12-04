//! The optional page crosses real Store media and keeps all key dimensions.
use super::{medium_fixture, physical_open};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    CanonicalDigestId, DurableCompositeCommitIdentity, DurableProductBranchIncarnation,
    DurableWorldOwnerIdentity, HomeIdentity, WorldOwnerSlotIdentity,
};
use worth_signal::facade::{
    durability::{
        DisclosureScopeKey, InputDependencyDigest, OverlayEntryKey, OverlayInputDependency,
        SchemaVersionDigest, SignalOverlayBasis, SignalOverlayPage,
    },
    NodeId,
};

#[test]
fn directory_reopen_admits_only_the_exact_intact_signal_page() {
    let directory = tempfile::tempdir().unwrap();
    let request = medium_fixture::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let (serving, _) = physical_open::open(directory.path(), true);
    let owner = DurableWorldOwnerIdentity::from_recorded(
        HomeIdentity::from_observed_bytes(serving.store_identity().bytes()).unwrap(),
        WorldOwnerSlotIdentity::from_recorded(0),
    );
    let branch = DurableProductBranchIncarnation::from_recorded(owner, 3);
    let first_commit = DurableCompositeCommitIdentity::from_recorded(owner, 9);
    let next_commit = DurableCompositeCommitIdentity::from_recorded(owner, 10);
    let digest = |byte| CanonicalDigestId::new([byte; 32]);
    let schema = SchemaVersionDigest::from_program(digest(1), digest(2));
    let upgraded = SchemaVersionDigest::from_program(digest(1), digest(3));
    let old_basis = SignalOverlayBasis::new(branch, first_commit, schema).unwrap();
    let next_basis = SignalOverlayBasis::new(branch, next_commit, schema).unwrap();
    let upgraded_basis = SignalOverlayBasis::new(branch, first_commit, upgraded).unwrap();
    let key = OverlayEntryKey {
        node_id: NodeId::new(14, 1),
        input_dependency_digest: InputDependencyDigest::from_inputs(&[
            OverlayInputDependency::Branched(digest(4)),
        ])
        .unwrap(),
        disclosure_scope_key: DisclosureScopeKey(digest(5)),
        schema_version_digest: schema,
    };
    let value = b"known derived output";
    let page = SignalOverlayPage::encode(old_basis, &[(key, value)], &execution).unwrap();
    let sibling = DurableProductBranchIncarnation::from_recorded(owner, 4);
    let sibling_basis = SignalOverlayBasis::new(sibling, first_commit, schema).unwrap();
    assert!(SignalOverlayPage::readmit(sibling_basis, page.bytes(), &execution).is_none());
    for slot in 1..=4 {
        serving
            .persist_signal_overlay_page(slot, &execution, &page)
            .expect("publish the checksum-bound leaf");
    }
    drop(serving.close());

    let path = directory
        .path()
        .join("families/signal-overlays/0000000000000000-0000000000000003/00000004.page");
    let mut corrupt = std::fs::read(&path).unwrap();
    *corrupt.last_mut().unwrap() ^= 1;
    std::fs::write(path, corrupt).unwrap();

    let (serving, _) = physical_open::open(directory.path(), false);
    let lookup = |basis, slot, key| {
        serving.inspect_signal_overlay_page(basis, slot, &execution, |page| {
            page.lookup(key).map(<[u8]>::to_vec)
        })
    };
    assert_eq!(lookup(old_basis, 1, key).as_deref(), Some(value.as_slice()));
    let mismatches = [
        OverlayEntryKey {
            node_id: NodeId::new(14, 2),
            ..key
        },
        OverlayEntryKey {
            input_dependency_digest: InputDependencyDigest::from_inputs(&[
                OverlayInputDependency::Branched(digest(6)),
            ])
            .unwrap(),
            ..key
        },
        OverlayEntryKey {
            disclosure_scope_key: DisclosureScopeKey(digest(7)),
            ..key
        },
        OverlayEntryKey {
            schema_version_digest: upgraded,
            ..key
        },
    ];
    for mismatch in mismatches {
        assert_eq!(lookup(old_basis, 1, mismatch), None);
    }
    assert_eq!(lookup(old_basis, 0, key), None, "missing page");
    assert_eq!(lookup(next_basis, 2, key), None, "head mismatch");
    assert_eq!(lookup(upgraded_basis, 3, key), None, "program mismatch");
    assert_eq!(lookup(old_basis, 4, key), None, "corrupt payload");
    let replacement_key = mismatches[3];
    let replacement = SignalOverlayPage::encode(
        upgraded_basis,
        &[(replacement_key, b"new authored program output")],
        &execution,
    )
    .unwrap();
    serving
        .persist_signal_overlay_page(3, &execution, &replacement)
        .expect("replace the obsolete leaf");
    assert_eq!(lookup(old_basis, 3, key), None);
    assert_eq!(
        lookup(upgraded_basis, 3, replacement_key).as_deref(),
        Some(b"new authored program output".as_slice()),
    );
    drop(serving.close());
}

#[test]
fn a_volatile_input_refuses_a_persisted_dependency_digest() {
    let stable = OverlayInputDependency::Branched(CanonicalDigestId::new([7; 32]));
    assert!(
        InputDependencyDigest::from_inputs(&[stable, OverlayInputDependency::Volatile]).is_none()
    );
}
