//! Open reviews and diverged branch bases survive logical and physical reclamation.
use std::num::NonZeroUsize;

use worth_query_host::facade::branches::ResumedReview;
use worth_query_host::facade::historical_cursor::{
    CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest,
};
use worth_query_host::facade::storage::{
    NestedDropPolicy, PhysicalReclaimBudget, PinId, PinScope, PinSpec,
};

use super::reviewing::{conflicted, digest, key, propose, resolved_by_source, retitle};
use super::*;

#[test]
fn reclamation_preserves_divergence_and_an_open_review_through_reopen() {
    on_each_medium("retained-review", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(room.main(), "bolt", retitle("main bolt"));
        room.edit(side, "bolt", retitle("side bolt"));
        for i in 0..4 {
            room.edit(room.main(), "nut", Edit::Receive(i));
            room.edit(side, "nut", Edit::Receive(i));
        }
        reclaim(&room);
        let before = pins(&room);
        let review = conflicted(propose(&room, room.main(), side, "retained draft")).id();
        assert_eq!(
            pins(&room).len(),
            before.len() + 1,
            "the durable review owns one frontier"
        );
        let review_pin = pins(&room)
            .into_iter()
            .find(|pin| !before.contains(pin))
            .unwrap();
        refuse_caller_pin_changes(&room, review_pin);
        reclaim(&room);

        let room = room.reopened();
        reclaim(&room);
        assert_eq!(
            pins(&room).len(),
            before.len() + 1,
            "the review still owns its frontier"
        );
        let session = room.session();
        let branches = session.branches();
        let ResumedReview::Open(open) = branches.resume_review(review).unwrap() else {
            panic!("the retained review still has its conflict");
        };
        let proposal = resolved_by_source(&room, open);
        branches
            .approve_merge(
                room.main(),
                &proposal,
                digest(&room, &proposal),
                room.revision(room.main()),
                key("approve retained draft"),
            )
            .unwrap();
        assert_eq!(room.item(room.main(), "bolt").unwrap().title, "side bolt");
        assert_eq!(room.on_hand(room.main(), "nut"), 112);
        assert_eq!(pins(&room), before, "approval releases its frontier");
        branches.delete_branch(&named("side")).unwrap();
        reclaim(&room);
    });
}

pub(super) fn reclaim(room: &Stockroom) {
    room.home
        .runtime()
        .with_host_advancement(|phase| {
            room.home
                .primary_graph()
                .try_reclaim_retired_storage(&phase)
                .unwrap();
        })
        .unwrap();
    if room.home.is_directory() {
        let request = SerialRequest::from_memory(
            SerialMemoryBudget::new(Some(64 << 20)),
            CancellationSource::new().token(),
            None,
        );
        let execution = ExecutionRequest::serial(&request);
        room.home.checkpoint(&execution).unwrap();
        assert!(room
            .home
            .storage()
            .reclaim_within_budget(&execution, PhysicalReclaimBudget::new(64, 64 << 20),)
            .unwrap()
            .is_some());
    }
}

fn refuse_caller_pin_changes(room: &Stockroom, pin: PinId) {
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(1 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let storage = room.home.storage();
    let pins = storage.frontier_pins().unwrap();
    assert!(pins.expire(&execution, pin).is_err());
    let nested_drop_policy = NestedDropPolicy::RetainUntilChildrenDrain;
    for (scope, parent_pin) in [
        (PinScope::new(0x7265_7669_6577), None),
        (PinScope::new(1), Some(pin)),
    ] {
        let spec = PinSpec {
            scope,
            parent_pin,
            nested_drop_policy,
        };
        assert!(pins.pin(&execution, spec).is_err());
    }
}

fn pins(room: &Stockroom) -> Vec<PinId> {
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(1 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let storage = room.home.storage();
    let pins = storage.frontier_pins().unwrap();
    let page = pins
        .list(&execution, None, NonZeroUsize::new(64).unwrap())
        .unwrap();
    assert!(page.next_after().is_none());
    page.pins().to_vec()
}
