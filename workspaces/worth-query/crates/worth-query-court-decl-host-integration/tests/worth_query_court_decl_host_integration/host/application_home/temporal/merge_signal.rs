//! The selected root's merged inputs reach the actual Signal clock and previous-value cell.
use super::*;
use worth_query_host::facade::{
    branches::{BranchName, MergeOutcome, PreviewOutcome},
    primary_graph::{
        BackpressurePosture, BridgeLiveSubscriptionOptions, BridgeManagedSignalSubscriptionOptions,
        DeliveryCoalescing, ObservationPolicy,
        WorthQueryConditionalClockObservationOutcome::Accepted,
        WorthQueryConditionalExecutionTerminal as Terminal,
    },
};
use worth_query_testkit_host::facade::host::temporal_conditional_operation::{
    schema::current_read::TemporalIntentReadRequest, writeback_grant::WriteSummary,
};

#[test]
fn merged_gate_and_fast_forwarded_input_reach_signal_with_their_own_previous_values() {
    let path = fixture::location();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    for directory in [false, true] {
        let home = with_bootstrap_advancement_from_request(execution, |phase| {
            if directory {
                temporal::directory::writeback_directory_request(path.clone())
            } else {
                temporal::directory::writeback_memory_request()
            }
            .open_in_advancement(&phase)
        })
        .unwrap()
        .unwrap();
        {
            let scope = temporal::request_scope();
            let principal = temporal::block_on(
                temporal::admit_identity_adapter(home.runtime().installed_schema())
                    .authenticate((), &scope),
            )
            .unwrap();
            let session = home.session(&principal);
            let main = session.branch();
            let branches = session.branches();
            let cut = |name| {
                let at = branches.observe(main).unwrap().revision();
                branches
                    .create_branch(main, &BranchName::new(name).unwrap(), at)
                    .unwrap()
                    .branch()
            };
            let edit = |branch, text: &str, gate: Option<&str>, revision, key| {
                home.session(&principal)
                    .on_branch(branch)
                    .run_governed_with_key(
                        WriteSummary {
                            intent: "intent-1".to_owned(),
                            text: text.to_owned(),
                            revoke: false,
                            gate: gate.map(str::to_owned),
                            shared_gate: None,
                            rearm_at_revision: revision,
                        },
                        &key,
                    )
                    .unwrap();
            };
            let clock = home.runtime().conditional::<TemporalConditional>().unwrap();
            let installed = clock.as_ref().as_ref().unwrap();
            let observe_basis = |branch| {
                let app = home.runtime();
                let selected = app
                    .with_host_advancement(|phase| app.on_branch(branch).select(&phase).unwrap())
                    .unwrap();
                let mut port = selected
                    .conditional_clock(&execution, &installed.clock)
                    .unwrap();
                let events = port
                    .subscribe_signal(
                        &execution,
                        BridgeManagedSignalSubscriptionOptions {
                            observation: ObservationPolicy::visited(),
                            delivery: BridgeLiveSubscriptionOptions {
                                coalescing: DeliveryCoalescing::BoundedBatch(2),
                                backpressure: BackpressurePosture::OverflowMarker,
                            },
                        },
                    )
                    .unwrap();
                let Accepted(observed) = port.observe(&execution) else {
                    panic!("the selected head must admit its clock");
                };
                assert_eq!(observed.failed_operation_count(), 0);
                let [wake] = observed.execution_provenance() else {
                    panic!("one due wake on selected head")
                };
                let previous = wake
                    .previous_temporal_value()
                    .expect("the ready wake carries its previous value")
                    .clone();
                let batch = events
                    .read_one(&execution)
                    .unwrap()
                    .unwrap_or_else(|| panic!("a settled Signal transaction for {wake:?}"));
                let [delivery] = batch.deliveries() else {
                    panic!("one Signal delivery")
                };
                assert_eq!(delivery.cause().previous_temporal_value(), Some(&previous));
                events.acknowledge(&execution, &batch).unwrap();
                assert!(events.read_one(&execution).unwrap().is_none());
                (wake.intent_revision(), wake.terminal(), previous)
            };

            let (revision, terminal, original) = observe_basis(main);
            assert_eq!(revision, 1);
            assert_eq!(terminal, Terminal::Committed);
            let side = cut("temporal-input");
            edit(main, "payload", Some("blocked"), Some(3), 11);
            edit(side, "from-merge", None, None, 12);
            let PreviewOutcome::Preview(plan) = branches.preview_merge(main, side).unwrap() else {
                panic!("divergent temporal changes")
            };
            assert!(matches!(
                branches.merge(main, side, plan.review().unwrap()).unwrap(),
                MergeOutcome::Merged { .. }
            ));
            installed.clock_control.push(2, 20);
            let (revision, terminal, merged) = observe_basis(main);
            assert_eq!(revision, 3);
            assert_eq!(
                terminal,
                Terminal::SuppressedRetained,
                "the merged wake uses the blocked gate"
            );
            assert_ne!(original, merged);
            assert_eq!(
                session
                    .query(TemporalIntentReadRequest {
                        identity: "intent-1".into()
                    })
                    .unwrap()[0]
                    .input,
                "from-merge"
            );

            let next = cut("temporal-forward");
            edit(next, "from-forward", Some("ready"), Some(4), 13);
            assert_eq!(
                branches
                    .fast_forward(next, branches.observe(next).unwrap().revision())
                    .unwrap(),
                main
            );
            installed.clock_control.push(3, 30);
            let (revision, terminal, forwarded) = observe_basis(next);
            assert_eq!(revision, 4);
            assert_eq!(
                terminal,
                Terminal::Committed,
                "the promoted wake uses the ready gate"
            );
            assert_ne!(merged, forwarded);
            let serving = home.session(principal);
            assert_eq!(
                serving
                    .query(TemporalIntentReadRequest {
                        identity: "intent-1".into()
                    })
                    .unwrap()[0]
                    .input,
                "from-forward"
            );
        }
        home.close(&execution).unwrap().reclaim();
    }
}
