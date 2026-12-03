//! Observe the persisted workflow deadline through the public Session.

use super::*;
use worth_dst::{DstRunner, Seed, Spec, Trace};
use worth_query_host::facade::{
    primary_graph::{WorthQueryApplicationAttemptDenialKind, WorthQueryRuntimeClock},
    runtime::time::system_time_sampler,
};

#[test]
fn workflow_deadline_dst_latches_across_rollback_and_reopen() {
    let path = super::super::super::fixture::location();
    let location = Location::Directory(path.clone());
    let start = system_time_sampler().wall().unwrap().unix_nanos() / 1_000_000_000;
    let spec = Spec::new(Seed::new(811), start, 1);
    let trace = DstRunner::run(&spec, |_, runner| {
        let clock = runner.clock();
        let runtime_clock = WorthQueryRuntimeClock::from(clock.clone())
            .with_admission_clock(WorthQueryAdmissionClock::system());
        let (home, auth) = opening::open_with_clock(&location, runtime_clock.clone());
        let (operator, reviewer) = principals(&home);
        let session = home.session(&operator);
        let reader = home.session(&reviewer);
        let duration = Duration::from_secs(runner.rng().pick(&[30, 60, 120]));
        let deadline = Duration::from_secs(start) + duration;
        let limits = definition_limits().with_total_deadline(duration).unwrap();
        let (definition, _) = definition::unsigned_with_limits(limits);
        let definition = session_requests::publish_definition(&home, &session, definition, 4111);
        let (instance, discovery) = session_requests::start(&home, &session, definition, 4112);

        clock.advance(duration);
        wall_row(runner.trace(), &runtime_clock, deadline)?;
        assert_deadline_elapsed(&home, &session, instance.clone(), 4113);
        deadline_row(runner.trace(), "Attempt", &reader, &discovery)?;

        clock.step_wall_back(duration + Duration::from_secs(1));
        wall_row(runner.trace(), &runtime_clock, deadline)?;
        assert_deadline_elapsed(&home, &session, instance, 4114);
        deadline_row(runner.trace(), "Attempt", &reader, &discovery)?;
        drop(reader);
        drop(session);
        drop(auth);
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();

        let (home, auth) = opening::open_with_clock(&location, runtime_clock);
        assert_eq!(
            home.open_disposition(),
            WorthQueryHomeOpenDisposition::Opened
        );
        let (_, reviewer) = principals(&home);
        let session = home.session(&reviewer);
        deadline_row(runner.trace(), "ReopenWorkflow", &session, &discovery)?;
        drop(session);
        drop(auth);
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
        Ok::<_, std::io::Error>(())
    })
    .unwrap();
    std::fs::remove_dir_all(path).unwrap();
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("workflow-deadline.ndjson"), trace.as_bytes()).unwrap();
    }
}

fn wall_row(
    trace: &mut Trace,
    clock: &WorthQueryRuntimeClock,
    deadline: Duration,
) -> std::io::Result<()> {
    let wall = Duration::from_nanos(clock.sampler().wall().unwrap().unix_nanos());
    let reading = u8::from(wall >= deadline);
    trace.push_json(&format!(r#"{{"action":"SetWall","reading":{reading}}}"#))
}

fn deadline_row(
    trace: &mut Trace,
    action: &str,
    reader: &Session<'_>,
    original: &Original,
) -> std::io::Result<()> {
    let frontier = frontier_at(
        &reader.pin_snapshot().unwrap(),
        reader
            .workflow_vocabulary::<GovernedDocumentWorkflow>()
            .unwrap(),
        original,
    );
    let latched = frontier.state == WorthQueryWorkflowObservedState::DeadlineElapsed;
    assert!(latched);
    assert_eq!(
        frontier.history, 0,
        "deadline latching writes no business transition"
    );
    trace.push_json(&format!(r#"{{"action":"{action}","latched":{latched}}}"#))
}

fn assert_deadline_elapsed(
    home: &Home,
    session: &Session<'_>,
    instance: PublishedWorkflowInstanceRef,
    idempotency: u64,
) {
    let result = session_requests::advance(home, session, instance, idempotency);
    assert!(matches!(
        result, WorkflowProgressOutcome::PreparationDenied(denial)
            if denial.kind() == WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed
    ));
}
