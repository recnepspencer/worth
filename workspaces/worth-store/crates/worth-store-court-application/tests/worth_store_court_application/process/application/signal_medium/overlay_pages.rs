//! The optional page crosses real Store media and keeps all key dimensions.
mod admission_trace;

use super::{medium_fixture, physical_open};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableProductBranchIncarnation, DurableWorldOwnerIdentity,
    HomeIdentity, WorldOwnerSlotIdentity,
};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_signal::facade::{
    durability::{
        DisclosureScopeKey, EncodedSignalOverlayPage, InputDependencyDigest, OverlayEntryKey,
        OverlayInputDependency, SchemaVersionDigest, SignalOverlayBasis, SignalOverlayPage,
        SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES,
    },
    NodeId,
};
use worth_store::physical_runtime::{
    ServingPhysicalRuntime, VolatileOverlayHead, VolatileOverlayPageKey,
};

fn page_key(
    basis: SignalOverlayBasis,
    scope: DisclosureScopeKey,
    slot: u32,
) -> VolatileOverlayPageKey {
    let head = VolatileOverlayHead::new(
        basis.branch(),
        basis.head_commit().ordinal(),
        *basis.schema_version().0.bytes(),
    );
    VolatileOverlayPageKey::new(head, *scope.0.bytes(), slot)
}

fn persist(
    serving: &ServingPhysicalRuntime,
    slot: u32,
    request: &ExecutionRequest<'_, '_>,
    page: &EncodedSignalOverlayPage,
) -> Option<()> {
    let key = page_key(page.basis(), page.scope(), slot);
    serving.persist_signal_overlay_page(key, request, page.bytes(), || true)
}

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
    let scope = key.disclosure_scope_key;
    let other_scope = OverlayEntryKey {
        disclosure_scope_key: DisclosureScopeKey(digest(6)),
        ..key
    };
    let second_row = OverlayEntryKey {
        node_id: NodeId::new(16, 1),
        ..key
    };
    let page = SignalOverlayPage::encode(
        old_basis,
        scope,
        &[(key, value), (second_row, b"")],
        &execution,
    )
    .unwrap();
    assert!(SignalOverlayPage::encode(
        old_basis,
        scope,
        &[(key, value), (other_scope, b"")],
        &execution,
    )
    .is_err());
    let hidden = SignalOverlayPage::encode(
        old_basis,
        other_scope.disclosure_scope_key,
        &[(other_scope, b"hidden output")],
        &execution,
    )
    .unwrap();
    persist(&serving, 1, &execution, &hidden).unwrap();
    let sibling = DurableProductBranchIncarnation::from_recorded(owner, 4);
    let sibling_basis = SignalOverlayBasis::new(sibling, first_commit, schema).unwrap();
    let foreign = SignalOverlayPage::readmit(sibling_basis, scope, page.bytes(), &execution);
    assert!(foreign.is_none());
    for slot in 1..=4 {
        persist(&serving, slot, &execution, &page).expect("publish the checksum-bound leaf");
    }
    let replacement_key = OverlayEntryKey {
        schema_version_digest: upgraded,
        ..key
    };
    let next = SignalOverlayPage::encode(next_basis, scope, &[(key, value)], &execution).unwrap();
    let replacement = SignalOverlayPage::encode(
        upgraded_basis,
        scope,
        &[(replacement_key, b"new authored program output")],
        &execution,
    )
    .unwrap();
    persist(&serving, 2, &execution, &next).unwrap();
    persist(&serving, 3, &execution, &replacement).unwrap();
    drop(serving.close());

    let path_for = |basis: SignalOverlayBasis, scope: DisclosureScopeKey, slot: u32| {
        directory.path().join(format!(
            "families/signal-overlays/0000000000000000-0000000000000003/{:016x}-{}/{}-{slot:08x}.page",
            basis.head_commit().ordinal(),
            basis.schema_version().0.render_hex(),
            scope.0.render_hex()
        ))
    };
    // Supply intact old bytes at the newer addresses. A hit must validate the
    // header independently of the physical address.
    std::fs::copy(
        path_for(old_basis, scope, 2),
        path_for(next_basis, scope, 2),
    )
    .unwrap();
    std::fs::copy(
        path_for(old_basis, scope, 3),
        path_for(upgraded_basis, scope, 3),
    )
    .unwrap();
    std::fs::copy(
        path_for(old_basis, scope, 1),
        path_for(old_basis, other_scope.disclosure_scope_key, 5),
    )
    .unwrap();
    let path = path_for(old_basis, scope, 4);
    let mut corrupt = std::fs::read(&path).unwrap();
    *corrupt.last_mut().unwrap() ^= 1;
    std::fs::write(path, corrupt).unwrap();

    let (serving, _) = physical_open::open(directory.path(), false);
    let lookup = |basis, slot, key: OverlayEntryKey| {
        let scope = key.disclosure_scope_key;
        serving.inspect_signal_overlay_page(
            page_key(basis, scope, slot),
            SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES as u64,
            &execution,
            |bytes| {
                let page = SignalOverlayPage::readmit(basis, scope, bytes, &execution)?;
                page.lookup(key).map(<[u8]>::to_vec)
            },
        )
    };
    assert_eq!(lookup(old_basis, 1, key).as_deref(), Some(value.as_slice()));
    assert_eq!(
        lookup(old_basis, 1, second_row).as_deref(),
        Some(b"".as_slice()),
    );
    assert_eq!(
        lookup(old_basis, 1, other_scope).as_deref(),
        Some(b"hidden output".as_slice()),
    );
    let mismatched_scope = lookup(old_basis, 5, other_scope);
    assert_eq!(mismatched_scope, None, "scope mismatch");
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
        replacement_key,
    ];
    for mismatch in mismatches {
        assert_eq!(lookup(old_basis, 1, mismatch), None);
    }
    assert_eq!(lookup(old_basis, 0, key), None, "missing page");
    let mismatched_head = lookup(next_basis, 2, key);
    let mismatched_version = lookup(upgraded_basis, 3, replacement_key);
    let corrupted = lookup(old_basis, 4, key);
    assert_eq!(mismatched_head, None, "head mismatch");
    assert_eq!(mismatched_version, None, "program mismatch");
    assert_eq!(corrupted, None, "corrupt payload");
    admission_trace::write(admission_trace::AdmissionOutcomes {
        exact: lookup(old_basis, 1, key).is_some(),
        foreign: foreign.is_some(),
        moved: mismatched_head.is_some(),
        upgraded: mismatched_version.is_some(),
        wrong_scope: mismatched_scope.is_some(),
        corrupt: corrupted.is_some(),
    });
    persist(&serving, 1, &execution, &replacement).expect("build a new version of the same slot");
    assert_eq!(lookup(old_basis, 1, key).as_deref(), Some(value.as_slice()));
    assert_eq!(
        lookup(upgraded_basis, 1, replacement_key).as_deref(),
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
