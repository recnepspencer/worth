use worth_store::physical_runtime::ShutdownFlushPolicy;

use super::HomeCustodyParticipant::{
    Blobs, Checkpoint, GlobalRelational, QueryJournal, Relational, SignalOverlay,
};
use super::{
    HomeCustodyParticipant, HomeLifecycleEvent, HomeLifecycleHooks, HomeLifecycleRegistry,
};

#[test]
fn every_event_reaches_each_registered_participant_in_dependency_order() {
    let registry = registry();
    let mut home = RecordedHome::default();
    let policy = ShutdownFlushPolicy::FlushAndClose;
    registry.open(&mut home).unwrap();
    registry.checkpoint(&mut home).unwrap();
    registry.fork(&mut home).unwrap();
    let report = registry.shutdown(&mut home, policy);

    let dependency_order = [
        QueryJournal,
        Blobs,
        Relational,
        GlobalRelational,
        SignalOverlay,
        Checkpoint,
    ];
    let shutdown_order = [
        Checkpoint,
        SignalOverlay,
        GlobalRelational,
        Relational,
        Blobs,
        QueryJournal,
    ];
    let expected = [
        HomeLifecycleEvent::Open,
        HomeLifecycleEvent::Checkpoint,
        HomeLifecycleEvent::Fork,
    ]
    .into_iter()
    .flat_map(|event| dependency_order.map(|participant| (participant, event)))
    .chain(shutdown_order.map(|participant| (participant, HomeLifecycleEvent::Shutdown(policy))))
    .collect::<Vec<_>>();

    assert_eq!(home.events, expected);
    assert_eq!(
        report.outcomes,
        shutdown_order.map(|participant| (participant, Ok(())))
    );
}

#[test]
fn shutdown_records_errors_and_still_reaches_every_later_participant() {
    let registry = registry();
    let mut home = RecordedHome {
        shutdown_failures: vec![
            (SignalOverlay, "overlay busy"),
            (Relational, "close failed"),
        ],
        ..RecordedHome::default()
    };
    let policy = ShutdownFlushPolicy::ImmediateFenceClose;
    let report = registry.shutdown(&mut home, policy);

    assert_eq!(
        home.events,
        [
            Checkpoint,
            SignalOverlay,
            GlobalRelational,
            Relational,
            Blobs,
            QueryJournal
        ]
        .map(|participant| (participant, HomeLifecycleEvent::Shutdown(policy)))
    );
    assert_eq!(
        report.outcomes,
        [
            (Checkpoint, Ok(())),
            (SignalOverlay, Err("overlay busy")),
            (GlobalRelational, Ok(())),
            (Relational, Err("close failed")),
            (Blobs, Ok(())),
            (QueryJournal, Ok(())),
        ]
    );
}

fn registry() -> HomeLifecycleRegistry<RecordedHome, &'static str> {
    macro_rules! record_hooks {
        ($participant:ident) => {
            HomeLifecycleHooks {
                open: |home| home.record($participant, HomeLifecycleEvent::Open),
                checkpoint: |home| home.record($participant, HomeLifecycleEvent::Checkpoint),
                fork: |home| home.record($participant, HomeLifecycleEvent::Fork),
                shutdown: |home, policy| {
                    home.record($participant, HomeLifecycleEvent::Shutdown(policy))
                },
            }
        };
    }

    HomeLifecycleRegistry {
        query_journal: record_hooks!(QueryJournal),
        blobs: record_hooks!(Blobs),
        relational: record_hooks!(Relational),
        global_relational: record_hooks!(GlobalRelational),
        signal_overlay: record_hooks!(SignalOverlay),
        checkpoint: record_hooks!(Checkpoint),
    }
}

#[derive(Default)]
struct RecordedHome {
    events: Vec<(HomeCustodyParticipant, HomeLifecycleEvent)>,
    shutdown_failures: Vec<(HomeCustodyParticipant, &'static str)>,
}

impl RecordedHome {
    fn record(
        &mut self,
        participant: HomeCustodyParticipant,
        event: HomeLifecycleEvent,
    ) -> Result<(), &'static str> {
        self.events.push((participant, event));
        if matches!(event, HomeLifecycleEvent::Shutdown(_)) {
            if let Some((_, error)) = self
                .shutdown_failures
                .iter()
                .find(|(failed, _)| *failed == participant)
            {
                return Err(error);
            }
        }
        Ok(())
    }
}
