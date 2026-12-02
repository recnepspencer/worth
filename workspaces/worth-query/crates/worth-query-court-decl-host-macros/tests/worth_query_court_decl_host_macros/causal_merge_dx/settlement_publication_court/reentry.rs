//! Synchronous same-lane subscriber reentry when recovery wakes fire.
use super::*;
use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    task::{Context, Wake, Waker},
};
use worth_query_host::facade::primary_graph::BridgeLiveSubscriptionWake;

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
pub(super) fn assert_recovery_wakes_after_branch_release(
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
