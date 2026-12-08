//! Child execution of the process-kill plan; all parks use the existing Store gates.
pub(crate) use std::path::Path;
pub(crate) use {
    crate::killed_child, crate::process_kill::await_mutation_seam,
    crate::process_kill::child_wal_profile, crate::process_kill::encode,
    crate::process_kill::script, crate::process_kill::Stop, crate::process_kill::LOCATION_ENV,
    crate::process_kill::MARKERS_ENV, crate::process_kill::ROLE_ENV, crate::workload,
    crate::workload::Step, std::path::PathBuf, std::time::Instant,
    worth_execution::ExecutionRequest,
    worth_store::physical_runtime::production::PhysicalCheckpointStep,
};

/// The World-owned Home: only it can checkpoint (a worldless Home refuses).
pub(crate) type WorldHome =
    worth_store_application::WorldReadmittedApplicationHome<(), (), (), (), ()>;

/// The child: run the plan for its stop, park, announce, and wait to die.
pub(crate) fn child(stop: Stop, location: &Path, markers: &Path) -> ! {
    let deadline = std::time::Instant::now() + crate::killed_child::PARK_DEADLINE;
    let script = script();
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let fixture = crate::durable_run::world::open(
        location,
        crate::schema_transition::SOURCE,
        true,
        &execution,
    )
    .expect("the child's World Home opens");
    let home = &fixture.home;
    let (completed, parked) = stop.plan(&script);
    crate::durable_run::world::apply(home, &execution, &script.steps[..completed]);
    if let (crate::process_kill::Stop::CheckpointAcknowledged(_), Some(profile)) =
        (stop, child_wal_profile())
    {
        crate::process_kill::child::cleanup_wal::cover_segments_at_next_checkpoint(
            home,
            profile.wal_segment_bytes(),
        );
    }
    if matches!(
        stop,
        crate::process_kill::Stop::CheckpointCarried(_)
            | crate::process_kill::Stop::CheckpointReturned
    ) {
        home.checkpoint(&execution).unwrap();
    }
    let acknowledged = crate::workload::artifacts_of(&execution, home.relational().runtime());
    crate::killed_child::announce(&markers.join("acknowledged"), &encode(&acknowledged));
    let transitions = crate::branch_lifecycle::artifacts_of_world(home);
    crate::killed_child::announce(&markers.join("transitions"), &encode(&transitions));
    let seam = match stop {
        crate::process_kill::Stop::Commit(seam)
        | crate::process_kill::Stop::BranchTransition(seam)
        | crate::process_kill::Stop::Archive(seam)
        | crate::process_kill::Stop::RequestDeletion(seam)
        | crate::process_kill::Stop::Delete(seam)
        | crate::process_kill::Stop::Checkpoint(seam)
        | crate::process_kill::Stop::CheckpointMembers(seam) => seam,
        crate::process_kill::Stop::CheckpointAcknowledged(step) => {
            acknowledged_checkpoint(home, markers, step)
        }
        crate::process_kill::Stop::CheckpointCarried(seam) => seam,
        crate::process_kill::Stop::BeforeFirstCheckpoint
        | crate::process_kill::Stop::AboveCheckpoint
        | crate::process_kill::Stop::CheckpointReturned => {
            let live = acknowledged.len().to_string();
            crate::killed_child::announce(
                &markers.join("transition-live"),
                transitions.len().to_string().as_bytes(),
            );
            crate::killed_child::announce(&markers.join("ready"), live.as_bytes());
            crate::killed_child::park();
        }
    };
    let target = &script.steps[parked.expect("a parked step")];
    std::thread::scope(|scope| {
        let mut gate = home
            .physical_serving_for_test()
            .certification_pause_physical_mutation_at(seam);
        let worker = scope.spawn(|| {
            let request = crate::workload::serial_request();
            let execution = worth_execution::ExecutionRequest::serial(&request);
            match target {
                crate::workload::Step::Checkpoint => home
                    .checkpoint(&execution)
                    .map(|_| ())
                    .map_err(|stop| format!("{stop:?}")),
                step if step.is_lifecycle() => step
                    .lifecycle(home.relational().runtime(), &execution)
                    .map_err(|stop| format!("{stop:?}")),
                _ => target
                    .commit(home.relational().runtime(), &execution)
                    .map(|_| ())
                    .map_err(|stop| format!("{stop:?}")),
            }
        });
        if !await_mutation_seam(&gate, &worker, deadline) {
            // A late arrival must not deadlock scope teardown after a failed
            // assertion. Preserve the actual attempt's result in the failure.
            gate.release();
            panic!("{stop:?}: target did not park: {:?}", worker.join());
        }
        if matches!(stop, crate::process_kill::Stop::Checkpoint(_)) {
            // This small fixture's new members form one batch. Its durable
            // root does not select the checkpoint; the following anchored
            // append is the decision the existing checkpoint court judges.
            // The paused worker owns a clone of the arrived gate. Replacing
            // the registry entry arms its next visit; releasing the old gate
            // cannot release this new one (neither gate unregisters on Drop).
            let anchor = home
                .physical_serving_for_test()
                .certification_pause_physical_mutation_at(seam);
            gate.release();
            gate = anchor;
            if !await_mutation_seam(&gate, &worker, deadline) {
                gate.release();
                panic!("{stop:?}: anchor did not park: {:?}", worker.join());
            }
        }
        if let crate::workload::Step::Fork { target } = target {
            assert!(
                home.relational().runtime().branch_identity(target).is_err(),
                "{stop:?}: fork installed before durable publication returned"
            );
        }
        // The Store seam may hold its publication locks. Inspect the live
        // catalog here; exporting old artifacts can perform cold Store reads.
        let live = home
            .relational()
            .runtime()
            .history()
            .immutable_commit_count()
            .to_string();
        crate::killed_child::announce(
            &markers.join("transition-live"),
            crate::branch_lifecycle::live_count(home.relational().runtime())
                .to_string()
                .as_bytes(),
        );
        crate::killed_child::announce(&markers.join("ready"), live.as_bytes());
        crate::killed_child::park();
    })
}

/// A one-way handshake between the checkpoint's observer and this child.
type Flag = std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>;

fn raise(flag: &Flag) {
    *flag.0.lock().unwrap() = true;
    flag.1.notify_all();
}

fn raised_by(flag: &Flag, deadline: Instant) -> bool {
    let mut raised = flag.0.lock().unwrap();
    while !*raised {
        let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
            return false;
        };
        raised = flag.1.wait_timeout(raised, left).unwrap().0;
    }
    true
}

/// These Store gates run only after the home has selected the new directory
/// and acknowledged publication back to Relational's region bindings. The
/// gate is armed once the anchor is selected, so a Store maintenance
/// checkpoint (retirement coverage) passing the same step earlier is not it.
pub(crate) fn acknowledged_checkpoint(
    home: &WorldHome,
    markers: &Path,
    step: worth_store::physical_runtime::production::PhysicalCheckpointStep,
) -> ! {
    let operation = home
        .checkpoint_operation(Default::default())
        .expect("the World Home owns its checkpoint operation");
    let (selected, armed) = (Flag::default(), Flag::default());
    let request = crate::workload::serial_request();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let deadline = std::time::Instant::now() + crate::killed_child::PARK_DEADLINE;
    std::thread::scope(|scope| {
        let observer = {
            let (selected, armed) = (selected.clone(), armed.clone());
            Box::new(move || {
                raise(&selected);
                assert!(raised_by(&armed, deadline), "the child arms its gate");
            })
        };
        let worker = scope
            .spawn(|| operation.checkpoint_with_native_ack_observer_for_test(&execution, observer));
        assert!(
            raised_by(&selected, deadline),
            "checkpoint did not select its anchor: {:?}",
            worker.is_finished()
        );
        let gate = home
            .physical_serving_for_test()
            .pause_physical_checkpoint_at(step);
        raise(&armed);
        while !gate.await_arrival() {
            if worker.is_finished() || std::time::Instant::now() >= deadline {
                gate.release();
                panic!(
                    "physical checkpoint did not arrive at {step:?}: {:?}",
                    worker.join()
                );
            }
        }
        assert!(!worker.is_finished());
        assert_eq!(
            crate::selected_checkpoint::generation_from_serving(home.physical_serving_for_test()),
            2
        );
        crate::killed_child::announce(
            &markers.join("transition-live"),
            crate::branch_lifecycle::live_count(home.relational().runtime())
                .to_string()
                .as_bytes(),
        );
        crate::killed_child::announce(
            &markers.join("ready"),
            home.relational()
                .runtime()
                .history()
                .immutable_commit_count()
                .to_string()
                .as_bytes(),
        );
        crate::killed_child::park();
    })
}
