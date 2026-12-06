//! Same-branch Directory publication while an authored Signal graph is serving.
use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Barrier,
};
use worth_query_host::facade::{
    primary_graph::WorthQueryApplicationUncommitted, WorthQueryHostSession,
    WorthQuerySessionRunDenial, WorthQueryUserFacingRefusal,
};
use worth_query_testkit_host::facade::host::temporal_conditional_operation::{
    schema::current_read::TemporalIntentReadRequest,
    writeback_grant::{SummaryDenial, WriteSummary},
};

type Session<'home> = WorthQueryHostSession<'home, TemporalHostSchema, TemporalInstallationProgram>;
const WRITERS: u64 = 4;
const WAVES: u64 = 16;

#[test]
fn contending_authored_directory_writes_survive_cold_reopen() {
    let path = fixture::location();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let open = || {
        with_bootstrap_advancement_from_request(execution, |phase| {
            temporal::directory::writeback_directory_request(path.clone())
                .open_in_advancement(&phase)
        })
        .unwrap()
        .unwrap()
    };

    let home = open();
    let (initial_generation, final_input) = {
        let session = session(&home);
        let initial_generation = generation(&session);
        for wave in 0..WAVES {
            contend(&home, &session, &execution, wave);
            assert_eq!(
                generation(&session),
                initial_generation + (wave + 1) * WRITERS
            );
        }
        (initial_generation, current_input(&session))
    };
    home.close(&execution).unwrap().reclaim();

    let home = open();
    {
        let session = session(&home);
        assert_eq!(generation(&session), initial_generation + WAVES * WRITERS);
        assert_eq!(current_input(&session), final_input);
    }
    home.close(&execution).unwrap().reclaim();
}

fn contend(
    home: &Home,
    session: &Session<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    wave: u64,
) {
    let write = |writer| {
        let key = 1 + wave * WRITERS + writer;
        session.run_governed_with_key(summary_write(format!("write-{key}")), &key)
    };
    let start = Barrier::new(WRITERS as usize + 2);
    let writes_finished = AtomicBool::new(false);
    let (writes, signal_reader) = std::thread::scope(|threads| {
        let writers: Vec<_> = (0..WRITERS)
            .map(|writer| {
                let start = &start;
                let write = &write;
                threads.spawn(move || {
                    start.wait();
                    (writer, write(writer))
                })
            })
            .collect();
        let query_reader = threads.spawn(|| {
            start.wait();
            loop {
                assert!(!current_input(session).is_empty());
                if writes_finished.load(Ordering::Acquire) {
                    break;
                }
            }
        });
        let signal_reader = threads.spawn(|| {
            start.wait();
            read_signal(home, session, execution, &writes_finished)
        });
        let writes: Vec<_> = writers.into_iter().map(|writer| writer.join()).collect();
        writes_finished.store(true, Ordering::Release);
        query_reader.join().unwrap();
        (writes, signal_reader.join().unwrap())
    });

    let retries: Vec<_> = writes
        .into_iter()
        .filter_map(|result| {
            let (writer, result) = result.unwrap();
            assert_retryable(session, wave, writer, result.err()?);
            Some(writer)
        })
        .collect();
    for writer in retries {
        write(writer).unwrap_or_else(|cause| {
            panic!("wave {wave}, writer {writer} after contention: {cause:?}")
        });
    }
    assert_eq!(signal_reader, Ok(()), "wave {wave} Signal admission");
}

fn read_signal(
    home: &Home,
    session: &Session<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    writes_finished: &AtomicBool,
) -> Result<(), String> {
    let app = home.runtime();
    let installed = app.conditional::<TemporalConditional>().unwrap();
    let clock = &installed
        .as_ref()
        .as_ref()
        .expect("authored Signal graph")
        .clock;
    loop {
        let selected = app
            .with_host_advancement(|phase| app.on_branch(session.branch()).select(&phase))
            .unwrap()
            .map_err(|cause| format!("{cause:?}"))?;
        // Admission reads the Signal binding without advancing the clock.
        selected
            .conditional_clock(execution, clock)
            .map_err(|cause| format!("{cause:?}"))?;
        if writes_finished.load(Ordering::Acquire) {
            return Ok(());
        }
    }
}

fn assert_retryable(
    session: &Session<'_>,
    wave: u64,
    writer: u64,
    cause: WorthQuerySessionRunDenial<SummaryDenial>,
) {
    let summary = match &cause {
        WorthQuerySessionRunDenial::Request(request) => request.user_summary(),
        WorthQuerySessionRunDenial::Uncommitted(outcome) => {
            if let WorthQueryApplicationUncommitted::ProductUnpublished(effects) = outcome.as_ref()
            {
                let subsequent = session.run_governed_with_key(
                    summary_write("after-unpublished".to_owned()),
                    &(WAVES * WRITERS + 1),
                );
                panic!(
                    "wave {wave}, writer {writer}: {cause:?}, before effect: {:?}, next writer: {subsequent:?}",
                    effects.before_effect_refusal()
                );
            }
            outcome.user_summary()
        }
        _ => panic!("wave {wave}, writer {writer}: {cause:?}"),
    };
    assert!(
        summary.retryable(),
        "wave {wave}, writer {writer}: {cause:?}"
    );
}

fn session(home: &Home) -> Session<'_> {
    let scope = temporal::request_scope();
    let authentication = temporal::admit_identity_adapter(home.runtime().installed_schema());
    let principal = temporal::block_on(authentication.authenticate((), &scope)).unwrap();
    home.session(principal)
}

fn generation(session: &Session<'_>) -> u64 {
    session
        .branches()
        .observe(session.branch())
        .unwrap()
        .commit_generation()
}

fn current_input(session: &Session<'_>) -> String {
    let rows = session
        .query(TemporalIntentReadRequest {
            identity: "intent-1".to_owned(),
        })
        .unwrap();
    assert_eq!(rows.len(), 1);
    rows[0].input.clone()
}

fn summary_write(text: String) -> WriteSummary {
    WriteSummary {
        intent: "intent-1".to_owned(),
        text,
        revoke: false,
        gate: None,
        shared_gate: None,
        rearm_at_revision: None,
    }
}
