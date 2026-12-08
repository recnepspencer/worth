use tempfile::tempdir;

use worth_store::physical_runtime::{
    PhysicalDispatchDenial, PhysicalDispatchRoute, PhysicalEffectObligation,
    PhysicalWorkOperationFamily, PhysicalWorkPreEffectDenial,
};
use worth_store_testkit_store::physical_record_journeys::physical_work::{
    dispatch::{admitted_write, ready_work},
    fixture::{
        mutation_pair::foreground_saturation_fixture,
        runtime::serving_from_initialization_with_work_profile, semantic_work::work_fixture,
    },
};

#[test]
fn cancelled_ready_work_is_denied_before_dispatch() {
    let root = tempdir().unwrap();
    let (profile, _, mutation_request) = work_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let ready = ready_work(&serving, mutation_request);
    let before = serving.media_counters();

    assert_eq!(
        serving
            .cancel_physical_work(ready.consumer_handle())
            .unwrap(),
        PhysicalEffectObligation::NotDispatched
    );
    assert!(matches!(
        serving.admit_physical_dispatch(ready, PhysicalDispatchRoute::RecordWrite),
        Err(PhysicalDispatchDenial::PreEffect(
            PhysicalWorkPreEffectDenial::ConsumerCancelled
        ))
    ));
    assert_eq!(serving.media_counters(), before);
    serving.close();
}

#[test]
fn a_write_cannot_be_laundered_onto_the_read_route() {
    let root = tempdir().unwrap();
    let (profile, _, mutation_request) = work_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let ready = ready_work(&serving, mutation_request);
    let before = serving.media_counters();

    assert!(matches!(
        serving.admit_physical_dispatch(ready, PhysicalDispatchRoute::RecordRead),
        Err(PhysicalDispatchDenial::RouteMismatch {
            operation: PhysicalWorkOperationFamily::ArtifactRangeWrite,
            route: PhysicalDispatchRoute::RecordRead,
        })
    ));
    assert_eq!(serving.media_counters(), before);
    serving.close();
}

#[test]
fn disjoint_ready_work_dispatches_independently() {
    let root = tempdir().unwrap();
    let (profile, requests) = foreground_saturation_fixture();
    let [first_request, second_request, _, _] = requests;
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let before = serving.media_counters();

    let start = std::sync::Barrier::new(2);
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            start.wait();
            admitted_write(&serving, first_request)
        });
        let second = scope.spawn(|| {
            start.wait();
            admitted_write(&serving, second_request)
        });
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_ne!(first.intent().identity(), second.intent().identity());
    assert_eq!(serving.media_counters(), before);
    drop((first, second));
    serving.close();
}

#[test]
fn ready_work_cannot_dispatch_on_another_store() {
    let first_root = tempdir().unwrap();
    let second_root = tempdir().unwrap();
    let (profile, _, mutation_request) = work_fixture();
    let first = serving_from_initialization_with_work_profile(first_root.path(), profile.clone());
    let second = serving_from_initialization_with_work_profile(second_root.path(), profile);
    let ready = ready_work(&first, mutation_request);
    let before = second.media_counters();

    assert!(matches!(
        second.admit_physical_dispatch(ready, PhysicalDispatchRoute::RecordWrite),
        Err(PhysicalDispatchDenial::PreEffect(
            PhysicalWorkPreEffectDenial::ForeignStore
        ))
    ));
    assert_eq!(second.media_counters(), before);
    first.close();
    second.close();
}
