use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{ArtifactCeiling, FixedArtifact, ReadGrant, UnchargedRead};
use worth_store::physical_runtime::{
    FilesystemAccessPosture, FilesystemMediaAdmission, PhysicalRuntimeAdmission, PhysicalStore,
    QualifiedRecoveryFilesystemMedia,
};
use worth_store_physical_format::integrity::{
    validate_bootstrap_catalog, validate_current_root_selector,
    CurrentRootSelectorIntegrityValidation, IntegrityValidatedCurrentRootSelector,
    PhysicalArtifactScope, PhysicalByteRange,
};
use worth_store_physical_format::{
    BootstrapCatalog, CurrentRootCatalogEntry, CurrentRootCatalogGeneration, DurableRootSelector,
    PhysicalRecordFormatDeclaration, RootSelectorIdentity, RootSelectorRole, ROOT_SELECTOR_BYTES,
};

use super::super::admitted_artifact::IntegrityAdmittedRecoveryArtifact;
use super::super::{
    admit_current_root_selector, ObservedRecoverySource, RecoveryIntegrityIngressCounters,
    RecoveryIntegrityIngressObservationOutcome, RecoveryIntegrityIngressRejection,
};

#[test]
fn exact_c4_incarnation_and_scope_gate_typed_projection() {
    let parent = tempfile::tempdir().expect("test parent");
    let root = parent.path().join("recovery-source-binding");
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.clone())
            .expect("declared root"),
    )
    .expect("ordinary runtime admission");
    let admission =
        FilesystemMediaAdmission::production(FilesystemAccessPosture::CoordinatedServiceAccount);
    let media = match runtime.try_admit_filesystem_media(admission).into_raw() {
        TransitionOutcome::Success(media) => media,
        _ => panic!("ordinary media initialization failed"),
    };
    let store = media.store_identity();
    let _ = media.close();
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let selector = DurableRootSelector::new(
        store,
        format,
        RootSelectorIdentity::new(1).unwrap(),
        RootSelectorRole::Current,
        1,
        None,
        None,
    )
    .unwrap();
    let catalog = BootstrapCatalog::new(
        store,
        format,
        CurrentRootCatalogEntry::new(CurrentRootCatalogGeneration::new(1).unwrap()),
    );
    let records = root.join("families").join("records");
    std::fs::create_dir_all(&records).unwrap();
    std::fs::write(records.join("root-current.selector"), selector.encode()).unwrap();
    std::fs::write(records.join("bootstrap.catalog"), catalog.encode()).unwrap();

    let media = QualifiedRecoveryFilesystemMedia::qualify_existing(&root)
        .unwrap()
        .admit_persisted_store()
        .unwrap();
    let mut discovery = media.bounded_discovery(4, 4096).unwrap();
    let source_a = discovery
        .read(
            ArtifactCeiling::fixed(FixedArtifact::CurrentRootSelector),
            ReadGrant::ceiling_only(),
        )
        .observed()
        .unwrap();
    let source_b = discovery
        .read(
            ArtifactCeiling::fixed(FixedArtifact::CurrentRootSelector),
            ReadGrant::ceiling_only(),
        )
        .observed()
        .unwrap();
    let bootstrap_source = discovery
        .read(
            ArtifactCeiling::fixed(FixedArtifact::BootstrapCatalog),
            ReadGrant::ceiling_only(),
        )
        .observed()
        .unwrap();
    let bootstrap_source_b = discovery
        .read(
            ArtifactCeiling::fixed(FixedArtifact::BootstrapCatalog),
            ReadGrant::ceiling_only(),
        )
        .observed()
        .unwrap();
    let selector_scope = PhysicalArtifactScope::current_root_selector(
        store,
        format,
        PhysicalByteRange::new(0, ROOT_SELECTOR_BYTES as u64).unwrap(),
    );

    let mut counters = RecoveryIntegrityIngressCounters::default();
    let Ok(admitted) = admit_current_root_selector(
        ObservedRecoverySource::complete(&source_a, selector_scope),
        validate_selector(&source_a, selector_scope),
    ) else {
        panic!("the exact current selector source was not admitted")
    };
    assert_eq!(admitted.project().role(), RootSelectorRole::Current);

    let substituted = admit_current_root_selector(
        ObservedRecoverySource::complete(&source_b, selector_scope),
        validate_selector(&source_a, selector_scope),
    );
    assert!(matches!(
        substituted,
        Err(RecoveryIntegrityIngressRejection::SourceIncarnationMismatch)
    ));

    let bootstrap_scope = PhysicalArtifactScope::bootstrap_catalog(
        store,
        format,
        PhysicalByteRange::new(0, catalog.encode().len() as u64).unwrap(),
    );
    let input = ObservedRecoverySource::complete(&bootstrap_source, bootstrap_scope)
        .input()
        .unwrap();
    let (validation, _) = validate_bootstrap_catalog(input, bootstrap_scope);
    let admitted = IntegrityAdmittedRecoveryArtifact::bind_bootstrap_catalog(
        &bootstrap_source,
        bootstrap_scope,
        validation,
        &mut counters,
    );
    let IntegrityAdmittedRecoveryArtifact::BootstrapCatalog(admitted) =
        admitted.into_outcome().unwrap()
    else {
        panic!("bootstrap admission routed to the wrong family")
    };
    let projection = admitted.project(&mut counters);
    assert_eq!(projection.record_format, format);
    assert_eq!(projection.current_root_generation.get(), 1);
    let bootstrap_input = ObservedRecoverySource::complete(&bootstrap_source, bootstrap_scope)
        .input()
        .unwrap();
    let (bootstrap_validation, _) = validate_bootstrap_catalog(bootstrap_input, bootstrap_scope);
    let substituted_bootstrap = IntegrityAdmittedRecoveryArtifact::bind_bootstrap_catalog(
        &bootstrap_source_b,
        bootstrap_scope,
        bootstrap_validation,
        &mut counters,
    );
    assert_eq!(
        substituted_bootstrap.observation().outcome(),
        RecoveryIntegrityIngressObservationOutcome::Rejected(
            RecoveryIntegrityIngressRejection::SourceIncarnationMismatch
        )
    );
    assert_eq!((counters.attempted, counters.admitted), (2, 1));
    assert_eq!(counters.rejected_source_binding, 1);
    assert_eq!(counters.owner_projection_entries, 1);
    assert_eq!(counters.owner_decoder_entries, 0);

    let wrong_scope =
        PhysicalArtifactScope::previous_root_selector(store, format, selector_scope.byte_range());
    assert!(matches!(
        admit_current_root_selector(
            ObservedRecoverySource::complete(&source_a, wrong_scope),
            validate_selector(&source_a, selector_scope),
        ),
        Err(RecoveryIntegrityIngressRejection::ScopeMismatch)
    ));
    drop(discovery.finish());
}

fn validate_selector<'media>(
    source: &'media worth_store::physical_runtime::ObservedRecoveryArtifact,
    scope: PhysicalArtifactScope,
) -> IntegrityValidatedCurrentRootSelector<'media> {
    let input = ObservedRecoverySource::complete(source, scope)
        .input()
        .expect("present selector");
    match validate_current_root_selector(input, scope).0 {
        CurrentRootSelectorIntegrityValidation::Intact(validated) => validated,
        CurrentRootSelectorIntegrityValidation::Rejected(_) => panic!("canonical selector"),
    }
}
