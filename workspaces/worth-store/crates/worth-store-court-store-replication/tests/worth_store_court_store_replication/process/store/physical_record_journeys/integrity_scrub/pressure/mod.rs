#[allow(unused_imports)]
use crate::physical_record_journeys::integrity_scrub::pressure::*;
use worth_store_testkit_store::integrity_scrub::assert_released;
use {
    crate::physical_record_journeys::integrity_scrub::pressure_world::read_record,
    crate::physical_record_journeys::integrity_scrub::pressure_world::snapshot,
    crate::physical_record_journeys::integrity_scrub::pressure_world::PressureWorld,
    crate::physical_record_journeys::integrity_scrub::pressure_world::PAGE_BYTES,
    crate::physical_record_journeys::integrity_scrub::pressure_world::RESIDENT_BYTES,
};

#[test]
fn bounded_scrub_preserves_foreground_progress_at_thirty_two_times_residency() {
    let parent = tempfile::tempdir().unwrap();
    let PressureWorld {
        serving,
        targets,
        records,
    } = crate::physical_record_journeys::integrity_scrub::pressure_world::PressureWorld::new(
        parent.path(),
    );
    let unchanged = snapshot(parent.path());
    let request = || {
        worth_store::physical_runtime::ManagedPhysicalIntegrityScrubRequest::new(
            serving.store_identity(),
            targets.iter().copied(),
            PAGE_BYTES,
            targets.len() as u64 * u64::from(PAGE_BYTES),
            std::time::Duration::from_secs(60),
        )
        .unwrap()
    };
    let mut cancelled = serving.start_physical_integrity_scrub(request()).unwrap();
    cancelled.cancellation().cancel();
    assert!(
        matches!(cancelled.next_window(), worth_store::physical_runtime::ManagedPhysicalIntegrityScrubProgress::Cancelled(c) if c.acquired_bytes == 0)
    );
    let mut scrub = serving.start_physical_integrity_scrub(request()).unwrap();

    assert_released(&serving);

    let resume = scrub.pause();
    assert!(matches!(
        scrub.next_window(),
        worth_store::physical_runtime::ManagedPhysicalIntegrityScrubProgress::Paused
    ));
    scrub.resume(resume).unwrap();
    let before_pressure = serving.residency_observation().counters();
    for (ordinal, target) in targets.iter().enumerate() {
        let worth_store::physical_runtime::ManagedPhysicalIntegrityScrubProgress::WindowInspected(
            window,
        ) = scrub.next_window()
        else {
            panic!("declared page window");
        };
        assert_eq!(window.ordinal, ordinal as u64);
        assert!(
            matches!(window.outcome, worth_store_physical_format::integrity::PhysicalIntegrityObservationOutcome::Intact(scope) if scope == target.scope())
        );
        assert_eq!(window.validation_counters.inspected_frames(), 1);
        assert_eq!(
            window.counters.acquired_bytes,
            (ordinal as u64 + 1) * u64::from(PAGE_BYTES)
        );
        assert_eq!(window.counters.peak_allocation_bytes, u64::from(PAGE_BYTES));
        assert_released(&serving);
        read_record(&serving, &records, (ordinal * 2).min(records.len() - 1));
        if ordinal == targets.len() / 2 {
            let evicted = serving.residency_observation().counters();
            assert!(evicted.evictions() > before_pressure.evictions());
            read_record(&serving, &records, 0);
            assert!(
                serving.residency_observation().counters().source_loads() > evicted.source_loads(),
                "ordinary record must refault between scrub windows"
            );
            assert!(ordinal + 1 < targets.len());
        }
        assert!(
            serving
                .residency_observation()
                .counters()
                .peak_resident_bytes()
                <= RESIDENT_BYTES
        );
    }
    assert!(
        matches!(scrub.next_window(), worth_store::physical_runtime::ManagedPhysicalIntegrityScrubProgress::Completed(c) if c.completed_windows == targets.len() as u64 && c.deferred_windows == 0)
    );
    assert_eq!(
        snapshot(parent.path()),
        unchanged,
        "scrub and reads preserve protected bytes and all paths; OS lease payload is excluded"
    );
    cancel_after_read(&serving, targets[0]);
    assert_eq!(snapshot(parent.path()), unchanged);
    close_with_outstanding_window(serving, targets[0]);
}
