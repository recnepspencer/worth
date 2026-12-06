//! Real Store pin admission when publication of its WAL-first root fails.
use super::{append, open, placement};
use crate::{
    media_case::with_world_serving,
    media_faults::{fail_before, FaultedMedia},
};
use std::num::NonZeroU64;
use worth_execution::ExecutionRequest;
use worth_store::{
    physical_runtime::{
        certification::MediaOperationRole, stability::durable_pins::PhysicalRootPinWrite,
        PhysicalMutationDeadline, ServingPhysicalRuntime,
    },
    pin_table::{RootPinDenial, RootPinDropPolicy},
};
use worth_store_application::{AchievedDurability, StoreCommitDurability};
use worth_store_ordered_journal::facade::OrderedJournalName;
use worth_store_testkit_application_oracle::facade::{home_opening, world_home};

#[test]
fn a_failed_wal_flush_withdraws_the_tentative_pin_without_journaling_it() {
    let directory = tempfile::tempdir().unwrap();
    let location = directory.path().join("failed-pin");
    let serial = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&serial);
    let durability = StoreCommitDurability::CheckpointSync {
        interval: NonZeroU64::new(1_000).unwrap(),
    };
    let faults = FaultedMedia::admit(&[(
        MediaOperationRole::SynchronizeFileState,
        NonZeroU64::MIN,
        fail_before(),
    )])
    .unwrap();
    let request = home_opening::request(
        &location,
        crate::workload::runtime_builder(crate::schema_transition::SOURCE),
    )
    .with_commit_durability(durability);
    let home = world_home::open(
        home_opening::with_media(request, faults.admission),
        &execution,
    )
    .unwrap();
    drop(home.bootstrap_root(&execution));
    home.home.checkpoint(&execution).unwrap();

    with_world_serving(&home, |serving| {
        assert_no_pins(serving);
        for key in [1, 2] {
            let commit = append(serving, [key; 32], &[key]);
            assert_eq!(
                commit
                    .into_acknowledgment()
                    .completed_breadth()
                    .achieved_durability(),
                AchievedDurability::ProcessCrashDurable,
            );
        }

        let activation = &faults.activations[0];
        activation.arm().unwrap();
        let outcome = serving.root_pins().unwrap().pin_current(
            None,
            RootPinDropPolicy::RetainUntilChildrenDrain,
            Vec::new(),
            PhysicalRootPinWrite {
                placement: placement(),
                deadline: PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            },
        );
        assert!(
            activation.is_consumed(),
            "pin publication reached the WAL flush fault"
        );
        assert_eq!(outcome.unwrap_err(), RootPinDenial::StorageUnavailable);
        assert_no_pins(serving);
    });
    drop(home);

    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, assert_no_pins);
    crate::durable_run::world::close(home, &execution);
}

fn assert_no_pins(serving: &ServingPhysicalRuntime) {
    let pins = serving.root_pins().unwrap();
    assert!(pins.restored(), "the durable pin inventory is available");
    assert_eq!(pins.live_pins(), 0, "no tentative pin survives");
    let journal = serving
        .ordered_journal(OrderedJournalName::physical_root_pins())
        .unwrap();
    assert_eq!(
        journal.head().unwrap(),
        None,
        "no pin acquisition was journaled"
    );
}
