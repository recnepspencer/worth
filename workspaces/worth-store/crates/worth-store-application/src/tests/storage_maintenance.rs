use std::time::Duration;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_store::physical_runtime::{
    ManagedPhysicalIntegrityScrubProgress as Progress, ManagedPhysicalIntegrityScrubRequest,
    PhysicalIntegrityScrubTarget,
};
use worth_store_physical_format::integrity::{PhysicalArtifactScope, PhysicalByteRange};
use worth_store_physical_format::{
    PhysicalArtifactReadTarget, PhysicalRecordFormatDeclaration, RecordArtifactFile,
};

#[test]
fn caller_stop_leaves_the_scrub_window_available_to_a_funded_request() {
    let directory = tempfile::tempdir().unwrap();
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let home = super::lifecycle::open(directory.path(), &execution);
    let storage = home.storage();
    let store = home.context.serving.store_identity();
    let length = std::fs::metadata(
        home.context
            .location
            .join("families/records/root-current.selector"),
    )
    .unwrap()
    .len();
    let target = PhysicalIntegrityScrubTarget::new(
        PhysicalArtifactReadTarget::Record(RecordArtifactFile::CurrentRootSelector),
        PhysicalArtifactScope::current_root_selector(
            store,
            PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
            PhysicalByteRange::new(0, length).unwrap(),
        ),
    )
    .unwrap();
    let intent = ManagedPhysicalIntegrityScrubRequest::new(
        store,
        [target],
        65_536,
        65_536,
        Duration::from_secs(30),
    )
    .unwrap();
    let mut scrub = storage.scrub(&execution, intent).unwrap();
    let cancellation = CancellationSource::new();
    let stopped = request.clone().with_cancellation(cancellation.token());
    cancellation.cancel();
    assert_eq!(
        scrub
            .next_window(&ExecutionRequest::serial(&stopped))
            .unwrap_err(),
        worth_execution::WorkCeilingDenial::Stopped(worth_execution::MapKernelStop::Cancelled)
    );
    assert!(matches!(
        scrub.next_window(&execution).unwrap(),
        Progress::WindowInspected(_)
    ));
    assert!(matches!(
        scrub.next_window(&execution).unwrap(),
        Progress::Completed(_)
    ));
    drop(scrub);
    assert!(matches!(
        home.close(&execution),
        crate::ApplicationHomeCloseOutcome::Closed { .. }
    ));
}
