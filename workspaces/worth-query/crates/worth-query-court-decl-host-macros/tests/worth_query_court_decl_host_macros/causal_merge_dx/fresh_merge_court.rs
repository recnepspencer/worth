use super::atomic_merge_court::{assert_target, diverged, reopen};
use super::fresh_measure::ForbiddenRead;
use super::measure::MeasureEvent;
use super::program::MeasureConfig;
use super::*;
use std::sync::{Arc, Mutex};
use worth_query_host::facade::branches::{BranchRequestKey, ProposeOutcome};

#[test]
fn atomic_derived_merge_uses_fresh_operation_and_refuses_history() {
    for directory in [None, Some(temp_home("fresh-operation"))] {
        for forbidden_read in [
            Some(ForbiddenRead::Predecessor),
            Some(ForbiddenRead::OutputField),
            None,
        ] {
            let clock = WorthQueryAdmissionClock::system();
            let trace = Arc::new(Mutex::new(Vec::new()));
            let home = program::open_with_config(
                directory.as_deref(),
                &clock,
                MeasureConfig {
                    trace: Some(trace.clone()),
                    forbidden_read: forbidden_read.clone(),
                    ..MeasureConfig::default()
                },
            );
            let workshop = Workshop { home, clock };
            let session = workshop.session();
            let main = session.branch();
            let side = diverged(&workshop, &session);
            assert_eq!(
                *trace.lock().unwrap(),
                [
                    MeasureEvent::Initial(2),
                    MeasureEvent::Preserved(2),
                    MeasureEvent::PreviousWidth(2)
                ]
            );
            let branches = session.branches();
            let before = branches.observe(main).unwrap().revision();
            let checkpoint = branches
                .open_change_stream(main, None)
                .unwrap()
                .checkpoint();
            let key = |name| BranchRequestKey::new(name).unwrap();
            let Ok(ProposeOutcome::Proposed(proposal)) =
                branches.propose_merge(main, before, side, key("propose-fresh"))
            else {
                panic!("the merge can be proposed");
            };
            let digest = branches.review_packet(proposal.id()).unwrap().digest();
            let approval =
                branches.approve_merge(main, &proposal, digest, before, key("approve-fresh"));
            assert_eq!(trace.lock().unwrap().pop(), Some(MeasureEvent::Fresh(2)));
            let revision = if forbidden_read.is_some() {
                assert!(approval.is_err(), "{approval:?}");
                assert_target(&session, program::DEPTH);
                before
            } else {
                let revision = approval.unwrap().settled_revision();
                assert_target(&session, 7);
                revision
            };
            assert_eq!(branches.observe(main).unwrap().revision(), revision);
            drop(session);

            let workshop = reopen(workshop, directory.as_deref());
            let session = workshop.session();
            let branches = session.branches();
            assert_eq!(
                branches.observe(session.branch()).unwrap().revision(),
                revision
            );
            let commits = branches
                .open_change_stream(session.branch(), Some(&checkpoint))
                .unwrap()
                .commits()
                .len();
            assert_eq!(commits, usize::from(forbidden_read.is_none()));
            assert_target(
                &session,
                if forbidden_read.is_some() {
                    program::DEPTH
                } else {
                    7
                },
            );
            drop(session);
            workshop.close();
            if let Some(path) = &directory {
                std::fs::remove_dir_all(path).unwrap();
            }
        }
    }
}
