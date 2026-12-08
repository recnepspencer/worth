#[allow(unused_imports)]
use crate::physical_record_journeys::physical_work::readiness::*;
use tempfile::tempdir;

use {
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::runtime::serving_from_initialization_with_work_profile,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::runtime::serving_from_open_with_work_profile,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::semantic_work::family_locality_fixture,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::semantic_work::work_fixture,
};

#[test]
fn store_admission_precedes_readiness_and_both_are_effect_free() {
    let root = tempdir().unwrap();
    let (profile, read_request, _) = work_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let receipt = success(serving.physical_read_submission().submit(read_request));
    let identity = receipt.identity();
    let before = serving.media_counters();

    let admitted = serving.admit_physical_work(receipt).unwrap();
    assert_eq!(admitted.intent().identity(), receipt.identity());
    let ready = serving.request_physical_work(admitted).unwrap();
    assert_eq!(ready.intent().identity(), receipt.identity());
    assert_eq!(serving.media_counters(), before);

    drop(ready);
    assert_eq!(serving.media_counters(), before);
    assert_eq!(
        serving.admit_physical_work(receipt).err(),
        Some(worth_store::physical_runtime::PhysicalWorkPreEffectDenial::CommandAbsent)
    );
    await_live_work_cleanup(&serving);
    let closed = serving.close();
    assert_eq!(closed.work().declared(), 1);
    assert_eq!(closed.work().residual(), 0);
    assert_eq!(
        closed.work().drain().released_before_dispatch(),
        &[identity]
    );
    assert_eq!(closed.work().unaccounted_terminal(), 0);
}

#[test]
fn stale_generation_and_unhealthy_serving_deny_before_readiness_or_media() {
    let stale_root = tempdir().unwrap();
    let unhealthy_root = tempdir().unwrap();
    let (profile, read_request, _) = work_fixture();
    let stale = serving_from_initialization_with_work_profile(stale_root.path(), profile.clone());
    let unhealthy = serving_from_initialization_with_work_profile(unhealthy_root.path(), profile);
    let stale_receipt = success(
        stale
            .physical_read_submission()
            .submit(read_request.clone()),
    );
    let unhealthy_receipt = success(unhealthy.physical_read_submission().submit(read_request));
    let stale_media = stale.media_counters();
    let unhealthy_media = unhealthy.media_counters();

    stale.certification_begin_lifecycle_termination();
    unhealthy.certification_require_serving_inspection();
    assert_eq!(
        stale.admit_physical_work(stale_receipt).err(),
        Some(worth_store::physical_runtime::PhysicalWorkPreEffectDenial::StaleGeneration)
    );
    assert_eq!(
        unhealthy.admit_physical_work(unhealthy_receipt).err(),
        Some(worth_store::physical_runtime::PhysicalWorkPreEffectDenial::UnhealthyServing)
    );
    assert_eq!(stale.media_counters(), stale_media);
    assert_eq!(unhealthy.media_counters(), unhealthy_media);
    stale.close();
    unhealthy.close();
}

#[test]
fn a_foreign_store_receipt_cannot_become_ready() {
    let first_root = tempdir().unwrap();
    let second_root = tempdir().unwrap();
    let (profile, read_request, _) = work_fixture();
    let first = serving_from_initialization_with_work_profile(first_root.path(), profile.clone());
    let second = serving_from_initialization_with_work_profile(second_root.path(), profile);
    let receipt = success(first.physical_read_submission().submit(read_request));
    let before = second.media_counters();

    assert_eq!(
        second.admit_physical_work(receipt).err(),
        Some(worth_store::physical_runtime::PhysicalWorkPreEffectDenial::ForeignStore)
    );
    assert_eq!(second.media_counters(), before);
    first.close();
    second.close();
}

#[test]
fn admitted_work_is_fenced_again_before_readiness() {
    let first_root = tempdir().unwrap();
    let second_root = tempdir().unwrap();
    let (profile, read_request, _) = work_fixture();
    let first = serving_from_initialization_with_work_profile(first_root.path(), profile.clone());
    let second = serving_from_initialization_with_work_profile(second_root.path(), profile);
    let receipt = success(first.physical_read_submission().submit(read_request));
    let admitted = first.admit_physical_work(receipt).unwrap();
    let before = second.media_counters();

    assert!(matches!(
        second.request_physical_work(admitted),
        Err(worth_store::physical_runtime::PhysicalWorkPreEffectDenial::ForeignStore)
    ));
    assert_eq!(second.media_counters(), before);
    first.close();
    second.close();
}

#[test]
fn lifecycle_change_between_admission_and_request_revokes_the_work() {
    let root = tempdir().unwrap();
    let (profile, read_request, _) = work_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let receipt = success(serving.physical_read_submission().submit(read_request));
    let admitted = serving.admit_physical_work(receipt).unwrap();
    let before = serving.media_counters();

    serving.certification_begin_lifecycle_termination();
    assert!(matches!(
        serving.request_physical_work(admitted),
        Err(worth_store::physical_runtime::PhysicalWorkPreEffectDenial::StaleGeneration)
    ));
    assert_eq!(serving.media_counters(), before);
    serving.close();
}

#[test]
fn read_and_write_families_become_ready_independently_without_media() {
    let root = tempdir().unwrap();
    let (profile, read_request, write_request) = family_locality_fixture();
    let serving = serving_from_initialization_with_work_profile(root.path(), profile);
    let read = serving
        .admit_physical_work(success(
            serving.physical_read_submission().submit(read_request),
        ))
        .unwrap();
    let write_receipt = match serving
        .physical_mutation_submission()
        .submit(write_request)
        .into_raw()
    {
        worth_proof::TransitionOutcome::Success(receipt) => receipt,
        outcome => panic!("physical work should declare: {outcome:?}"),
    };
    let write = serving.admit_physical_work(write_receipt).unwrap();
    let before = serving.media_counters();

    let read = serving.request_physical_work(read).unwrap();
    let write = serving.request_physical_work(write).unwrap();
    assert_ne!(read.ticket(), write.ticket());
    assert_eq!(serving.media_counters(), before);
    serving.close();
}

#[test]
fn reopening_the_runtime_preserves_readiness_descriptors_without_media_effects() {
    let root = tempdir().unwrap();
    let (profile, read_request, _) = work_fixture();
    let first = serving_from_initialization_with_work_profile(root.path(), profile.clone());
    let first_before = first.media_counters();
    let first_ready = ready_read(&first, read_request.clone());
    let first_descriptors = readiness_descriptors(&first_ready);
    assert_eq!(first.media_counters(), first_before);
    first.close();

    let rebuilt = serving_from_open_with_work_profile(root.path(), profile);
    let rebuilt_before = rebuilt.media_counters();
    let rebuilt_ready = ready_read(&rebuilt, read_request);
    assert_eq!(readiness_descriptors(&rebuilt_ready), first_descriptors);
    assert_eq!(rebuilt.media_counters(), rebuilt_before);
    rebuilt.close();
}
