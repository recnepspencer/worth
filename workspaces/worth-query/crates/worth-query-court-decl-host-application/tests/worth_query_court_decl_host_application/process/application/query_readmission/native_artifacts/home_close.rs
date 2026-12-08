//! D11 crosses the production Host, original Query and actual physical Home.
use super::*;
use worth_execution::{
    CancellationSource, MapKernelStop, MonotonicClock, SerialMemoryBudget, SerialRequest,
};
use worth_proof::TransitionOutcome;
use worth_query_host::facade::WorthQueryApplicationHome;
use worth_query_host::facade::WorthQueryApplicationHomeCloseReport::Directory;
use worth_runtime_world::facade::{RuntimeWorldCloseDenial, RuntimeWorldServiceDenial};
use worth_store::physical_runtime::{AdmissionError, PhysicalRuntimeAdmission, PhysicalStore};
mod killed_writer;
mod source_retirement;
type HostHome = WorthQueryApplicationHome<HomeIdentitySchema, HomeProgram>;
fn open(
    path: &std::path::Path,
    execution: ExecutionRequest<'_, '_>,
    initialized: Arc<AtomicUsize>,
    contacts: Arc<AtomicUsize>,
) -> HostHome {
    let request = fixture::request(path.to_path_buf(), build(), initialized, contacts);

    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .unwrap()
        .unwrap_or_else(|refused| panic!("actual Host admission: {refused:?}"))
}
fn serial(bytes: Option<u64>, deadline: Option<std::time::Instant>) -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(bytes),
        CancellationSource::new().token(),
        deadline.map(|instant| worth_execution::MonotonicClock::system().deadline_at(instant)),
    )
}
fn physical_media_admission() -> worth_store::physical_runtime::FilesystemMediaAdmission {
    use worth_store::physical_runtime::{FilesystemAccessPosture, FilesystemMediaAdmission};
    FilesystemMediaAdmission::production(FilesystemAccessPosture::CoordinatedServiceAccount)
}
fn assert_physical_lease_released(path: &std::path::Path) {
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(MonotonicClock::system(), path).unwrap(),
    )
    .expect("the retired Home must release the declared root");
    match runtime
        .try_admit_filesystem_media(physical_media_admission())
        .into_raw()
    {
        TransitionOutcome::Success(media) => {
            media.close();
        }
        _ => panic!("the retired Home must release the exclusive mutation lease"),
    }
}

fn assert_physical_lease_held(path: &std::path::Path) {
    match PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(MonotonicClock::system(), path).unwrap(),
    ) {
        Err(AdmissionError::DeclaredRootAlreadyAdmitted(_)) => {}
        Err(error) => panic!("unexpected runtime admission denial: {error:?}"),
        Ok(runtime) => match runtime
            .try_admit_filesystem_media(physical_media_admission())
            .into_raw()
        {
            TransitionOutcome::Deferred(_) => {}
            TransitionOutcome::Failed(failure) if failure.mutation_owner_contended() => {}
            TransitionOutcome::Success(media) => {
                media.close();
                panic!("the serving Home must hold the exclusive mutation lease");
            }
            _ => panic!("the lease probe must report contention"),
        },
    }
}

#[test]
fn fresh_read_host_physically_closes_with_original_retired_allocations_alive() {
    let path = tempfile::tempdir().unwrap();
    let live = serial(None, None);
    let execution = ExecutionRequest::serial(&live);
    let initialized = Arc::new(AtomicUsize::new(0));
    let contacts = Arc::new(AtomicUsize::new(0));
    let home = open(
        path.path(),
        execution,
        initialized.clone(),
        contacts.clone(),
    );
    assert_physical_lease_held(path.path());
    assert_eq!(balance(home.runtime()), 7);
    assert_eq!(initialized.load(Ordering::SeqCst), 1);
    let closed = home
        .close(&execution)
        .unwrap_or_else(|refused| panic!("same read Home must physically close: {refused:?}"));
    assert!(matches!(
        closed.outcome(),
        Directory(ApplicationHomeCloseOutcome::Closed {
            checkpoint: Ok(_),
            ..
        })
    ));
    assert_eq!(
        contacts.load(Ordering::SeqCst),
        0,
        "closing never invokes business"
    );
    assert_physical_lease_released(path.path());
    assert!(closed.is_closed());
    closed.reclaim();
}
#[test]
fn expired_host_close_preserves_the_same_serving_home_and_a_live_retry_physically_closes() {
    let path = tempfile::tempdir().unwrap();
    let initialized = Arc::new(AtomicUsize::new(0));
    let contacts = Arc::new(AtomicUsize::new(0));
    let live = serial(None, None);
    let execution = ExecutionRequest::serial(&live);
    let home = open(
        path.path(),
        execution,
        initialized.clone(),
        contacts.clone(),
    );
    assert!(matches!(
        set(home.runtime(), 8),
        WorthQueryApplicationMutationOutcome::Committed { result: 8, .. }
    ));
    let expired = serial(
        None,
        Some(std::time::Instant::now() - std::time::Duration::from_millis(1)),
    );
    let refused = home
        .close(&ExecutionRequest::serial(&expired))
        .err()
        .expect("original deadline refuses before seal");
    assert!(
        matches!(
            refused.directory_denial(),
            Some(ApplicationHomeCloseDenial::World(
                RuntimeWorldServiceDenial::Denied(RuntimeWorldCloseDenial::Stopped(
                    MapKernelStop::DeadlineElapsed
                ))
            ))
        ),
        "{refused:?}"
    );
    let home = refused
        .resume()
        .unwrap_or_else(|refused| panic!("pre-seal refusal retains a serving Home: {refused:?}"));
    assert_eq!(balance(home.runtime()), 8);
    assert_eq!(initialized.load(Ordering::SeqCst), 1);
    assert_eq!(contacts.load(Ordering::SeqCst), 1);
    let closed = home
        .close(&execution)
        .unwrap_or_else(|refused| panic!("same Home closes after live retry: {refused:?}"));
    assert!(matches!(
        closed.outcome(),
        Directory(ApplicationHomeCloseOutcome::Closed { .. })
    ));
    assert_physical_lease_released(path.path());
    // Physical lease release is observed while ALL retired allocations remain alive.
    assert!(closed.is_closed());
    closed.reclaim();
}
#[test]
fn host_checkpoint_memory_failure_is_reported_while_original_retired_owners_remain_physically_closed(
) {
    let path = tempfile::tempdir().unwrap();
    let live = serial(None, None);
    let execution = ExecutionRequest::serial(&live);
    let limits = ApplicationHomeCheckpointLimits::default();
    let control_bytes = ApplicationHomeCheckpointLimits::maintenance_control_memory_bytes()
        .expect("the actual worker reports its installation bill");
    let limits = limits.with_maintenance_allowance(limits.maintenance_work(), control_bytes);
    let request = fixture::request(
        path.path().to_path_buf(),
        build(),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    )
    .with_checkpoint_limits(limits);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| panic!("actual Host admission: {refused:?}"));
    // One real acknowledged journal tail requires payload memory during capture,
    // and the allowance leaves none. No checkpoint or handler result is fabricated.
    assert!(matches!(
        operations::set_key(home.runtime(), 0xd110, 8),
        WorthQueryApplicationMutationOutcome::Committed { result: 8, .. }
    ));
    assert_eq!(balance(home.runtime()), 8);
    // Automatic close capture uses the Home's own installed maintenance ledger.
    // Its exact worker bill is admitted, leaving no payload memory. The caller
    // independently funds original retirement; a capture failure cannot veto it.
    let closed = home.close(&execution).unwrap_or_else(|refused| {
        panic!("a failed checkpoint is reported without withholding close: {refused:?}")
    });
    match closed.outcome() {
        Directory(ApplicationHomeCloseOutcome::Closed {
            checkpoint: Err(cause),
            ..
        }) => {
            assert_checkpoint_memory_failure(cause);
        }
        Directory(ApplicationHomeCloseOutcome::Closed {
            checkpoint: Ok(_), ..
        }) => panic!("this declared memory ceiling must exercise the real capture failure"),
        Directory(ApplicationHomeCloseOutcome::CloseRefused { reason, .. }) => {
            panic!("checkpoint failure cannot veto physical Closed: {reason:?}")
        }
        _ => panic!("expected a directory Home close report"),
    }
    assert_physical_lease_released(path.path());
    closed.reclaim();
}

fn assert_checkpoint_memory_failure(cause: &ApplicationHomeCheckpointDenial) {
    use worth_execution::{
        ExecutionAllocationDenialClass as Allocation, ExecutionRequestArrayDenial as Array,
        LeaseDenial, WorkCeilingDenial,
    };
    use worth_relational::facade::{
        durability::RelationalNativeCheckpointCaptureDenial as Capture,
        transactions::RelationalExecutionDenialCause as Request,
    };
    use worth_store_relational::RelationalSectionCheckpointDenial as Section;
    use ApplicationHomeCheckpointDenial::{Execution, Native, Payload};
    let memory = |work: &WorkCeilingDenial| {
        matches!(
            work,
            WorkCeilingDenial::Admission(LeaseDenial::MemoryExhausted(_))
        )
    };
    let matched = matches!(
        cause,
        Native(Section::Capture(Capture::Request(
            Request::PolicyMemoryExhausted { .. }
                | Request::ProcessMemoryExhausted { .. }
                | Request::DeclaredMemoryExhausted { .. }
        )))
    ) || matches!(cause,
        Execution(work) | Native(Section::Execution(work)) | Payload(Array::Request(work))
            if memory(work)
    ) || matches!(cause,
        Native(Section::Capture(Capture::Allocation(denial))) | Payload(Array::Allocation(denial))
            if matches!(denial.classify(), Allocation::Request(work) if memory(&work))
    );
    assert!(
        matched,
        "expected the actual memory ceiling refusal: {cause:?}"
    );
}

#[test]
fn ordinary_mutation_host_physically_closes_with_original_retired_allocations_alive() {
    let path = tempfile::tempdir().unwrap();
    let live = serial(None, None);
    let execution = ExecutionRequest::serial(&live);
    let initialized = Arc::new(AtomicUsize::new(0));
    let contacts = Arc::new(AtomicUsize::new(0));
    let home = open(
        path.path(),
        execution,
        initialized.clone(),
        contacts.clone(),
    );
    assert!(matches!(
        set(home.runtime(), 8),
        WorthQueryApplicationMutationOutcome::Committed { result: 8, .. }
    ));
    assert_eq!(balance(home.runtime()), 8);
    let closed = home.close(&execution).unwrap_or_else(|refused| {
        panic!("original mutation Home must physically close: {refused:?}")
    });
    assert!(matches!(
        closed.outcome(),
        Directory(ApplicationHomeCloseOutcome::Closed {
            checkpoint: Ok(_),
            ..
        })
    ));
    assert_eq!(initialized.load(Ordering::SeqCst), 1);
    assert_eq!(
        contacts.load(Ordering::SeqCst),
        1,
        "retirement never reexecutes a supplier"
    );
    assert_physical_lease_released(path.path());
    assert!(closed.is_closed());
    closed.reclaim();
}

#[test]
fn held_original_publication_receipt_refuses_close_and_same_home_resumes() {
    use worth_query_host::facade::primary_graph::{
        WorthQueryHomeRetirementDenial as Denial, WorthQueryHomeRetirementOwner as Owner,
    };
    let path = tempfile::tempdir().unwrap();
    let live = serial(None, None);
    let execution = ExecutionRequest::serial(&live);
    let initialized = Arc::new(AtomicUsize::new(0));
    let contacts = Arc::new(AtomicUsize::new(0));
    let home = open(
        path.path(),
        execution,
        initialized.clone(),
        contacts.clone(),
    );
    let WorthQueryApplicationMutationOutcome::Committed { receipt, result: 8 } =
        set(home.runtime(), 8)
    else {
        panic!("one actual original publication");
    };
    let original_commit = receipt.commit_reference().clone();
    let refused = home
        .close(&execution)
        .err()
        .expect("actual retained publication receipt refuses before World seal");
    assert!(
        matches!(
            refused.query_denial(),
            Some(Denial::Busy(Owner::PublicationReceipts))
        ),
        "{refused:?}"
    );
    let home = refused.resume().unwrap_or_else(|refused| {
        panic!("same receipt refusal must preserve serving Home: {refused:?}")
    });
    assert_eq!(balance(home.runtime()), 8);
    assert_eq!(receipt.commit_reference(), &original_commit);
    assert!(matches!(
        operations::set_key(home.runtime(), 0xd11_ace, 9),
        WorthQueryApplicationMutationOutcome::Committed { result: 9, .. }
    ));
    assert_eq!(balance(home.runtime()), 9);
    assert_eq!(initialized.load(Ordering::SeqCst), 1);
    assert_eq!(contacts.load(Ordering::SeqCst), 2);
    assert_physical_lease_held(path.path());
    drop(receipt);
    let closed = home.close(&execution).unwrap_or_else(|refused| {
        panic!("same Home closes after the original receipt releases: {refused:?}")
    });
    assert!(closed.is_closed());
    assert_physical_lease_released(path.path());
    closed.reclaim();
}
