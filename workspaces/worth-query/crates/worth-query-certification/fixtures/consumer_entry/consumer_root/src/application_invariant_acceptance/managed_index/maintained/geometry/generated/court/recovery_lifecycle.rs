//! One recovery court against the real World for both materialization directions.
use super::*;
use serde_json::{json, Value};
use std::{convert::Infallible, num::NonZeroUsize, time::Duration};

type Scope = WorthQueryRequestScope;
type Source = WorthQueryObservedSource<source::Query>;

#[test]
fn generated_operations_share_recovery_postures_and_return_exact_custody() {
    recover(
        "suspension",
        pending_suspension,
        |world, recovery, scope| {
            world.continue_generated_output_suspension_recovery::<producer::Producer>(
                recovery, scope,
            )
        },
        Recovery::<GeneratedOutputSuspension>::release,
    );
    recover(
        "restoration",
        pending_restoration,
        |world, recovery, scope| {
            world.continue_generated_output_restoration_recovery(recovery, scope)
        },
        Recovery::<GeneratedOutputRestoration>::release,
    );
}

fn recover<Op>(
    operation_name: &str,
    begin: impl Fn(&host::Host, Source, &Scope) -> Recovery<Op>,
    retry: impl Fn(&host::Host, Recovery<Op>, &Scope) -> Result<Op::Output, RecoveryFailure<Op>>,
    release: impl Fn(Recovery<Op>) -> Result<RecoveryRelease<Op>, RecoveryReleaseFailure<Op>>,
) where
    Op: RecoverableOperation<Denial = Infallible>,
    Op::Released: InspectReturnedWorldRecord,
{
    let world = geometry();
    let foreign = geometry();
    let scope = authentication::request_scope();
    let (source, principal) = produce(&world, &scope);
    let request = world
        .runtime()
        .request(&principal, &scope)
        .on_branch(world.current_world());
    let recovery = begin(&world, source, &scope);
    let predecessor = request
        .retain_current_read()
        .unwrap()
        .selected_commit()
        .clone();
    let position = || {
        request
            .retain_current_read()
            .unwrap()
            .selected_commit()
            .clone()
    };
    let records = || {
        world
            .product_publication_recovery_page(None, NonZeroUsize::MIN)
            .unwrap()
    };
    let first = records();
    assert_eq!(first.rows().len(), 1);
    assert!(first.next_after().is_none());
    let handle = first.rows()[0].handle();
    {
        let retained = world.readmit_product_publication_recovery(handle).unwrap();
        let inspected = retained.inspect().unwrap();
        assert_eq!(inspected.expected_product().selected_commit(), &predecessor);
    }
    let record_present = || records().rows().iter().any(|row| row.handle() == handle);
    let mut states = vec![observation(
        "start",
        position() != predecessor,
        record_present(),
        false,
        "none",
    )];

    let stale = refused(retry(&foreign, recovery, &scope));
    assert_eq!(stale.stage(), &RecoveryStage::StaleOccurrence);
    assert_eq!(position(), predecessor);
    assert!(record_present());
    states.push(observation(
        "foreign_retry",
        position() != predecessor,
        record_present(),
        false,
        stop(stale.stage()),
    ));

    let cancelled = WorthQueryCancellationSource::new();
    cancelled.cancel();
    let denied = refused(retry(
        &world,
        stale.into_recovery(),
        &scope_with(&cancelled),
    ));
    assert!(matches!(denied.stage(), RecoveryStage::ExecutionDenied(
        worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial::Interrupted(
            worth_query_host::facade::application_contribution::WorthQueryManagedComputationInterruption::Cancelled
        )
    )));
    assert_eq!(position(), predecessor);
    assert!(record_present());
    states.push(observation(
        "denied_retry",
        position() != predecessor,
        record_present(),
        false,
        stop(denied.stage()),
    ));

    let cancelled = WorthQueryCancellationSource::new();
    let retry_scope = scope_with(&cancelled);
    let control = world.world_operation_control_for_test();
    let observer = control.observe_next_performed_publication_for_test(move |_| cancelled.cancel());
    let pending = refused(retry(&world, denied.into_recovery(), &retry_scope));
    drop(observer);
    assert_eq!(pending.stage(), &RecoveryStage::RecoveryHandoff);
    let published = position();
    assert_ne!(published, predecessor);
    assert!(record_present());
    states.push(observation(
        "interrupted_retry",
        position() != predecessor,
        record_present(),
        false,
        stop(pending.stage()),
    ));

    let retained = match release(pending.into_recovery()) {
        Err(RecoveryReleaseFailure::PendingSettlement(retained)) => retained,
        _ => panic!("published custody must finish settlement before release"),
    };
    assert_eq!(position(), published);
    assert!(record_present());
    states.push(observation(
        "release",
        position() != predecessor,
        record_present(),
        false,
        "pending_settlement",
    ));

    let _settled = retry(&world, retained, &scope)
        .unwrap_or_else(|failure| panic!("settlement stopped at {:?}", failure.stage()));
    assert_eq!(position(), published, "settlement cannot publish again");
    assert!(records().rows().is_empty());
    states.push(observation(
        "retry",
        position() != predecessor,
        record_present(),
        false,
        "none",
    ));
    emit(operation_name, "settlement", states);

    let world = geometry();
    let (source, principal) = produce(&world, &scope);
    let request = world
        .runtime()
        .request(&principal, &scope)
        .on_branch(world.current_world());
    let recovery = begin(&world, source, &scope);
    let predecessor = request
        .retain_current_read()
        .unwrap()
        .selected_commit()
        .clone();
    let records = || {
        world
            .product_publication_recovery_page(None, NonZeroUsize::MIN)
            .unwrap()
    };
    let first = records();
    assert_eq!(first.rows().len(), 1);
    assert!(first.next_after().is_none());
    let held = first.rows()[0].handle();
    let before_release = observation("start", false, first.rows().len() == 1, false, "none");
    let returned = release(recovery).unwrap().into_custody();
    let returned_exact = returned.is_record_for(&world, held);
    assert!(returned_exact);
    let published = request.retain_current_read().unwrap().selected_commit() != &predecessor;
    assert!(!published);
    emit(
        operation_name,
        "release",
        vec![
            before_release,
            observation(
                "release",
                published,
                records().rows().iter().any(|row| row.handle() == held),
                returned_exact,
                "none",
            ),
        ],
    );
}

fn geometry() -> host::Host {
    let config = Configuration::new(Arc::new(provider::Calls::default()));
    config
        .rules
        .capture_complete_source
        .store(true, Ordering::SeqCst);
    let prefix = Arc::new(prefix_observation::Calls::default());
    host::install_geometry(
        prefix.clone(),
        Arc::new(prefix_rule::Calls::new(prefix)),
        config,
    )
}

fn produce(
    world: &host::Host,
    scope: &Scope,
) -> (Source, WorthQueryAuthenticatedExternalPrincipal<Catalog>) {
    let principal = authentication::block_on(
        authentication::admit(world.installed_schema()).authenticate(
            authentication::LocalCredential::issued_for_model_owner(),
            scope,
        ),
    )
    .unwrap();
    population::native_b(world, &principal, scope);
    population::produce(world, &principal, scope);
    let source = world
        .runtime()
        .request(&principal, scope)
        .on_branch(world.current_world())
        .query(source::ReadDirectory {
            directory: "A".into(),
        })
        .execute()
        .unwrap()
        .observed_sources()[0]
        .clone();
    (source, principal)
}

fn pending_suspension(
    world: &host::Host,
    source: Source,
    _: &Scope,
) -> Recovery<GeneratedOutputSuspension> {
    match interrupted_publication(world, |scope| suspend(world, source, scope)) {
        Err(WorthQueryGeneratedOutputSuspensionFailure::ProductUnpublished(recovery)) => recovery,
        _ => panic!("interrupted suspension must return its unpublished World record"),
    }
}

fn pending_restoration(
    world: &host::Host,
    source: Source,
    scope: &Scope,
) -> Recovery<GeneratedOutputRestoration> {
    let suspended = suspend(world, source, scope).unwrap();
    let completed = reconstruction::complete(world, suspended, 20);
    match interrupted_publication(world, |scope| {
        world.restore_generated_output(completed, scope)
    }) {
        Err(WorthQueryGeneratedOutputRestorationFailure::ProductUnpublished(unpublished)) => {
            unpublished.into_recovery()
        }
        _ => panic!("interrupted restoration must return its unpublished World record"),
    }
}

fn suspend(
    world: &host::Host,
    source: Source,
    scope: &Scope,
) -> Result<WorthQuerySuspendedGeneratedOutput, WorthQueryGeneratedOutputSuspensionFailure> {
    world
        .with_host_advancement(|phase| {
            world
                .on_branch(world.current_world())
                .select(&phase)
                .unwrap()
        })
        .unwrap()
        .suspend_current_generated_output::<producer::Producer>(scope, source)
}

fn interrupted_publication<T>(world: &host::Host, publish: impl FnOnce(&Scope) -> T) -> T {
    let pause = world
        .world_operation_control_for_test()
        .pause_before_product_compare_for_test(NonZeroUsize::MIN);
    let cancellation = WorthQueryCancellationSource::new();
    let scope = scope_with(&cancellation);
    std::thread::scope(|threads| {
        let interrupt = threads.spawn(move || {
            assert!(pause.wait_until_reached(Duration::from_secs(10)));
            cancellation.cancel();
            pause.release();
        });
        let result = publish(&scope);
        interrupt.join().unwrap();
        result
    })
}

fn scope_with(cancellation: &WorthQueryCancellationSource) -> Scope {
    Scope::new(
        None,
        cancellation.token(),
        WorthQueryAdmissionClock::system(),
    )
}

fn refused<Op: RecoverableOperation>(
    result: Result<Op::Output, RecoveryFailure<Op>>,
) -> RecoveryFailure<Op> {
    match result {
        Err(failure) => failure,
        Ok(_) => panic!("the requested recovery stop must retain custody"),
    }
}

fn stop<Op: RecoverableOperation<Denial = Infallible>>(stage: &RecoveryStage<Op>) -> &'static str {
    match stage {
        RecoveryStage::StaleOccurrence => "stale_occurrence",
        RecoveryStage::ExecutionDenied(_) => "execution_denied",
        RecoveryStage::RecoveryHandoff => "handoff",
        _ => panic!("unexpected observed recovery posture: {stage:?}"),
    }
}

fn observation(
    action: &str,
    published: bool,
    record_present: bool,
    returned_custody: bool,
    stop: &str,
) -> Value {
    json!({
        "actionName": action,
        "published": published,
        "recordPresent": record_present,
        "returnedCustody": returned_custody,
        "stop": stop,
    })
}

fn emit(operation: &str, path: &str, mut states: Vec<Value>) {
    if let Some(directory) = std::env::var_os("WORTH_OPERATION_RECOVERY_ITF_DIR") {
        let file = std::path::PathBuf::from(directory).join(format!("{operation}-{path}.itf.json"));
        for (index, state) in states.iter_mut().enumerate() {
            state["#meta"] = json!({ "index": index });
        }
        let trace = json!({
            "#meta": { "format": "ITF", "description": format!("{operation} recovery {path}") },
            "vars": ["actionName", "published", "recordPresent", "returnedCustody", "stop"],
            "states": states,
        });
        std::fs::write(file, serde_json::to_vec_pretty(&trace).unwrap()).unwrap();
    }
}

trait InspectReturnedWorldRecord {
    fn is_record_for(
        &self,
        world: &host::Host,
        held: &worth_query_host::facade::world_management::ProductUnpublishedRecoveryHandle,
    ) -> bool;
}

impl InspectReturnedWorldRecord for WorthQueryProductUnpublishedRecovery {
    fn is_record_for(
        &self,
        world: &host::Host,
        held: &worth_query_host::facade::world_management::ProductUnpublishedRecoveryHandle,
    ) -> bool {
        let returned = self.inspect().unwrap();
        let retained = world.readmit_product_publication_recovery(held).unwrap();
        returned.attempt_identity() == retained.inspect().unwrap().attempt_identity()
    }
}
