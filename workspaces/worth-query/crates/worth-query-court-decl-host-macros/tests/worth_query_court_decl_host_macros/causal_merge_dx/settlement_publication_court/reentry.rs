//! Synchronous same-lane subscriber reentry when recovery wakes fire.
use super::*;
use crate::causal_merge_dx::sizing::Widen;
use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    task::{Context, Wake, Waker},
};
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome, primary_graph::BridgeLiveSubscriptionWake,
    WorthQuerySessionRunDenial,
};

struct Reenter {
    enter: Box<dyn Fn() -> bool + Send + Sync>,
    woken: AtomicBool,
}

impl Wake for Reenter {
    fn wake(self: Arc<Self>) {
        assert!(
            (self.enter)(),
            "the subscriber can enter the same branch lane synchronously"
        );
        self.woken.store(true, Ordering::SeqCst);
    }
}

/// Commits an initial edit, pauses a coupled settlement so its subscriber wake
/// stays pending, then invokes `replay` and verifies the subscriber wakes only
/// after the branch lane has been released.
fn assert_recovery_wakes_after_branch_release(
    initial: impl FnOnce(&Session<'_>, u64),
    replay: impl FnOnce(&Session<'_>, u64),
) {
    let workshop = Workshop::open(None);
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let session = workshop.session().with_live_wake(wake.clone());
    let watched = PART_IDS[0];
    let edited = PART_IDS[1];
    initial(&session, edited);
    let subscription = session.subscribe(ReadPart { part: watched }).unwrap();
    let generation = wake.generation();
    let application = workshop.home.runtime().runtime();
    let target = home_branch_observation(application, session.branch()).unwrap();
    let (_, runtime) = application.settlement_assembly_runtime_for_test();
    let lane = runtime
        .primary_provider_ref()
        .application_branch_commit_lane(&target);
    let reenter = Arc::new(Reenter {
        enter: Box::new(move || lane.try_enter().is_some()),
        woken: false.into(),
    });
    let waker = Waker::from(reenter.clone());
    let mut waiting = std::pin::pin!(wake.changed_since(generation));
    assert!(waiting
        .as_mut()
        .poll(&mut Context::from_waker(&waker))
        .is_pending());

    let completion = perform_settlement(&workshop, Cutover::Pause).unwrap();
    assert_eq!(wake.generation(), generation);
    assert!(!reenter.woken.load(Ordering::SeqCst));
    let settled = home_branch_observation(application, session.branch()).unwrap();
    assert_ne!(settled.selected_commit(), target.selected_commit());

    replay(&session, edited);
    assert!(reenter.woken.load(Ordering::SeqCst));
    assert_eq!(
        completion.take().unwrap().publication.composite_commit(),
        settled.selected_commit()
    );
    assert_eq!(part(&session, watched).width, 7);
    assert_eq!(
        home_branch_observation(application, session.branch())
            .unwrap()
            .selected_commit(),
        settled.selected_commit()
    );
    assert_eq!(part(&session, edited).width, 7);
    drop((subscription, target, settled));
    workshop.close();
}

/// Commits an ordinary keyed edit whose post-commit snapshot admission fails so
/// its subscriber wake stays pending, then invokes `replay` and verifies the
/// subscriber wakes only after the branch lane has been released.
fn assert_ordinary_writer_recovery_wakes_after_branch_release(
    initial: impl FnOnce(&Session<'_>, u64),
    replay: impl FnOnce(&Session<'_>, u64),
) {
    let workshop = Workshop::open(None);
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let session = workshop.session().with_live_wake(wake.clone());
    let watched = PART_IDS[0];
    let edited = PART_IDS[1];
    initial(&session, edited);
    let subscription = session.subscribe(ReadPart { part: watched }).unwrap();
    let generation = wake.generation();
    let application = workshop.home.runtime().runtime();
    let target = home_branch_observation(application, session.branch()).unwrap();
    let (_, runtime) = application.settlement_assembly_runtime_for_test();
    let provider = runtime.primary_provider_ref();
    let lane = provider.application_branch_commit_lane(&target);
    let reenter = Arc::new(Reenter {
        enter: Box::new(move || lane.try_enter().is_some()),
        woken: false.into(),
    });
    let waker = Waker::from(reenter.clone());
    let mut waiting = std::pin::pin!(wake.changed_since(generation));
    assert!(waiting
        .as_mut()
        .poll(&mut Context::from_waker(&waker))
        .is_pending());

    let held = provider
        .publication_fault_control_ref()
        .hold_snapshot_failure()
        .unwrap();
    let stopped = session.run_with_key(
        Widen {
            part: watched,
            width: 11,
        },
        &2_u64,
    );
    assert!(stopped.is_err(), "{stopped:?}");
    assert!(provider.has_pending_application_publication_for_test());
    assert_eq!(wake.generation(), generation);
    assert!(!reenter.woken.load(Ordering::SeqCst));
    let committed = home_branch_observation(application, session.branch()).unwrap();
    assert_ne!(committed.selected_commit(), target.selected_commit());
    drop(held);

    replay(&session, edited);
    assert!(reenter.woken.load(Ordering::SeqCst));
    assert!(!provider.has_pending_application_publication_for_test());
    assert_eq!(part(&session, watched).width, 11);
    assert_eq!(
        home_branch_observation(application, session.branch())
            .unwrap()
            .selected_commit(),
        committed.selected_commit()
    );
    drop((subscription, target, committed));
    workshop.close();
}

#[test]
fn interrupted_merge_replays_once_and_wakes_after_releasing_the_branch() {
    use crate::causal_merge_dx::atomic_merge_court::{assert_target, diverged, reopen};
    use worth_query_host::facade::branches::{BranchRequestKey, ProposeOutcome};

    for directory in [None, Some(temp_home("interrupted-reviewed-merge"))] {
        let workshop = Workshop::open(directory.as_deref());
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let session = workshop.session().with_live_wake(wake.clone());
        let main = session.branch();
        let side = diverged(&workshop, &session);
        let branches = session.branches();
        let before = branches.observe(main).unwrap().revision();
        let at = branches
            .open_change_stream(main, None)
            .unwrap()
            .checkpoint();
        let key = |name| BranchRequestKey::new(name).unwrap();
        let Ok(ProposeOutcome::Proposed(proposal)) =
            branches.propose_merge(main, before, side, key("propose"))
        else {
            panic!("the divergent changes can be proposed");
        };
        let digest = branches.review_packet(proposal.id()).unwrap().digest();
        let approve = || branches.approve_merge(main, &proposal, digest, before, key("approve"));

        let mut subscription = session.subscribe(ReadFootprint { part: 2 }).unwrap();
        let generation = wake.generation();
        let application = workshop.home.runtime().runtime();
        let target = home_branch_observation(application, main).unwrap();
        let (_, runtime) = application.settlement_assembly_runtime_for_test();
        let provider = runtime.primary_provider_ref();
        let lane = provider.application_branch_commit_lane(&target);
        let reenter = Arc::new(Reenter {
            enter: Box::new(move || lane.try_enter().is_some()),
            woken: false.into(),
        });
        let waker = Waker::from(reenter.clone());
        let mut waiting = std::pin::pin!(wake.changed_since(generation));
        assert!(waiting
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending());

        let held = provider
            .publication_fault_control_ref()
            .hold_snapshot_failure()
            .unwrap();
        let stopped = approve();
        assert!(stopped.is_err(), "{stopped:?}");
        assert!(provider.has_pending_application_publication_for_test());
        assert!(!reenter.woken.load(Ordering::SeqCst));
        assert_eq!(wake.generation(), generation);
        drop(held);

        let settled = approve().unwrap();
        assert!(reenter.woken.load(Ordering::SeqCst));
        assert!(!provider.has_pending_application_publication_for_test());
        assert_eq!(subscription.refresh(&session).unwrap().unwrap()[0].area, 28);
        assert_target(&session, 7);
        assert_eq!(
            approve().unwrap().settled_commit(),
            settled.settled_commit()
        );
        assert_eq!(
            branches
                .open_change_stream(main, Some(&at))
                .unwrap()
                .commits()
                .len(),
            1
        );
        subscription.close().unwrap();
        drop((session, target));

        let workshop = reopen(workshop, directory.as_deref());
        let session = workshop.session();
        assert_target(&session, 7);
        assert_eq!(measure(&workshop, &session, 2), 0);
        let branches = session.branches();
        assert_eq!(
            branches
                .open_change_stream(session.branch(), Some(&at))
                .unwrap()
                .commits()
                .len(),
            1
        );
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}

#[test]
fn an_authored_edit_resumes_settlement_and_wakes_after_releasing_the_branch() {
    let edit = |session: &Session<'_>, edited: u64| {
        session
            .batch()
            .ordered()
            .run(1_u64, |draft| {
                draft.push_stage::<ApplicationNoOutputGraph, _>(Widen {
                    part: edited,
                    width: 9,
                });
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
    };
    assert_recovery_wakes_after_branch_release(
        |session, edited| {
            assert!(matches!(
                edit(session, edited),
                Ok(WorthQueryEditEnvelopeOutcome::Committed(_))
            ));
        },
        |session, edited| {
            // Execute-mode replay enters authored-envelope resolution but
            // generates no second publication. The only wake is the settlement's.
            let replayed = edit(session, edited);
            assert!(
                matches!(
                    replayed,
                    Ok(WorthQueryEditEnvelopeOutcome::AlreadyCommitted(_)
                        | WorthQueryEditEnvelopeOutcome::RecoveredCommitted(_))
                ),
                "{replayed:?}"
            );
        },
    );
}

#[test]
fn a_single_binding_replay_resumes_settlement_and_wakes_after_releasing_the_branch() {
    let edit = |session: &Session<'_>, edited: u64| {
        session.run_with_key(
            Widen {
                part: edited,
                width: 9,
            },
            &1_u64,
        )
    };
    assert_recovery_wakes_after_branch_release(
        |session, edited| {
            assert!(edit(session, edited).is_ok());
        },
        |session, edited| {
            // Execute-mode single-binding replay enters
            // `resolve_admitted_application_idempotencies` without publishing a
            // second commit. The only subscriber wake is the settlement's.
            let replayed = edit(session, edited);
            assert!(
                matches!(
                    replayed,
                    Err(WorthQuerySessionRunDenial::AlreadyCommitted(_)
                        | WorthQuerySessionRunDenial::RecoveredCommitted(_))
                ),
                "{replayed:?}"
            );
        },
    );
}

#[test]
fn a_single_binding_replay_resumes_ordinary_writer_and_wakes_after_releasing_the_branch() {
    let edit = |session: &Session<'_>, edited: u64| {
        session.run_with_key(
            Widen {
                part: edited,
                width: 9,
            },
            &1_u64,
        )
    };
    assert_ordinary_writer_recovery_wakes_after_branch_release(
        |session, edited| {
            assert!(edit(session, edited).is_ok());
        },
        |session, edited| {
            // Execute-mode single-binding replay enters
            // `resolve_admitted_application_idempotencies` without publishing a
            // second commit. The only subscriber wake is the resumed ordinary
            // writer's.
            let replayed = edit(session, edited);
            assert!(
                matches!(
                    replayed,
                    Err(WorthQuerySessionRunDenial::AlreadyCommitted(_)
                        | WorthQuerySessionRunDenial::RecoveredCommitted(_))
                ),
                "{replayed:?}"
            );
        },
    );
}
