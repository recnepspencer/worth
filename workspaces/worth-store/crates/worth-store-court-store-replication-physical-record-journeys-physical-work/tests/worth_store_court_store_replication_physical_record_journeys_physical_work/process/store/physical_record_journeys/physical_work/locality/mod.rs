#[allow(unused_imports)]
use crate::physical_record_journeys::physical_work::locality::*;
use tempfile::tempdir;

use {
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::authority::admitted_named_contract,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::authority::security_scope,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::runtime::serving_from_initialization_with_work_profile,
};

#[test]
fn disjoint_read_bindings_progress_through_independent_routes() {
    let root = tempdir().unwrap();
    let (left_contract, left_identity, left_admission, witness) =
        admitted_named_contract("store.physical.work.left-read", 911, 1);
    let (right_contract, right_identity, right_admission, _) =
        admitted_named_contract("store.physical.work.right-read", 912, 1);
    let profile =
        worth_store::physical_runtime::PhysicalWorkProfileDeclaration::from_signal_aspects(
            security_scope(witness),
            [
                read_dependency(left_admission.clone()),
                read_dependency(right_admission.clone()),
            ],
        )
        .unwrap();
    let left_fact = projection_fact(&left_contract, left_identity.clone(), witness, "left");
    let right_fact = projection_fact(&right_contract, right_identity.clone(), witness, "right");
    let left_basis = worth_store::physical_runtime::PhysicalWorkSemanticBasis::projection(
        left_fact,
        left_admission,
    )
    .unwrap();
    let right_basis = worth_store::physical_runtime::PhysicalWorkSemanticBasis::projection(
        right_fact,
        right_admission,
    )
    .unwrap();
    let bindings = worth_store::physical_runtime::PhysicalSignalAspectBindingSet::from_profile(
        profile.clone(),
    );
    let left_route = bindings
        .binding_for_identity(&left_identity)
        .unwrap()
        .digest();
    let right_route = bindings
        .binding_for_identity(&right_identity)
        .unwrap()
        .digest();
    assert_ne!(left_route, right_route);
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let left = admit_read(
        &serving,
        request(
            left_basis,
            witness,
            worth_store_physical_format::RecordArtifactFile::BootstrapCatalog,
            0,
        ),
    );
    let right = admit_read(
        &serving,
        request(
            right_basis,
            witness,
            worth_store_physical_format::RecordArtifactFile::RootManifest { generation: 1 },
            0,
        ),
    );
    let before = serving.media_counters();

    std::thread::scope(|scope| {
        let left = scope.spawn(|| serving.request_physical_work(left));
        let right = scope.spawn(|| serving.request_physical_work(right));
        let left = left.join().unwrap().unwrap();
        let right = right.join().unwrap().unwrap();
        assert_ne!(left.ticket(), right.ticket());
    });

    assert_eq!(serving.media_counters(), before);
    serving.close();
}
