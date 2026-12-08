//! Entries staged by owners ride in the next led publication's WAL member;
//! a follower's entries join the lead before any effect or refuse it; and a
//! led publication beyond one batch's byte limit splits into the staged
//! prefix and the lead, two members, without failing or poisoning the Home.
use super::*;
use std::sync::{Arc, Mutex};
use worth_store::physical_runtime::{
    OrderedJournalFollower, OrderedJournalFollowerFate, OrderedJournalFollowerRefusal,
    OrderedJournalLead, OrderedJournalStagedFate,
};
use worth_store_ordered_journal::facade::OrderedJournalName;

fn stage(
    serving: &ServingPhysicalRuntime,
    journal: OrderedJournalName,
    position: u64,
    bytes: usize,
    placement: AdmittedRecordPlacementPolicy,
) -> worth_store::physical_runtime::OrderedJournalStagedTicket {
    let mut payload = payload(journal, position);
    payload.resize(bytes.max(payload.len()), 0x5a);
    serving
        .ordered_journal(journal)
        .unwrap()
        .stage(OrderedJournalPublication::new(
            position,
            payload,
            placement,
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
        ))
        .unwrap_or_else(|denial| panic!("stage {journal:?} {position}: {denial:?}"))
}

fn lead(
    position: u64,
    bytes: usize,
    placement: AdmittedRecordPlacementPolicy,
) -> OrderedJournalPublication {
    let mut payload = payload(commits(), position);
    payload.resize(bytes.max(payload.len()), 0xa5);
    OrderedJournalPublication::new(
        position,
        payload,
        placement,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
}

fn committed(ticket: &worth_store::physical_runtime::OrderedJournalStagedTicket) -> u64 {
    match ticket.fate() {
        OrderedJournalStagedFate::Committed(entry) => entry.position(),
        other => panic!("a staged entry's real receipt: {other:?}"),
    }
}

#[test]
fn staged_entries_ride_in_the_led_publication_as_one_wal_member() {
    let world =
        PhysicalResidencyStoreWorld::initialize_for_recovery("staged-lead").expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let first = stage(serving, ledger(), 1, 0, placement);
    let second = stage(serving, transitions(), 1, 0, placement);
    assert_eq!(first.fate(), OrderedJournalStagedFate::Staged);
    let before = mutations(serving);
    serving
        .publish_led(commits(), lead(1, 0, placement), (1, [1; 32]), None)
        .expect("the led publication commits");
    let after = mutations(serving);
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (1, 1),
        "one WAL member"
    );
    assert_eq!((committed(&first), committed(&second)), (1, 1));
    assert_eq!(serving.staged_journal_entries(), 0);
    // A withdrawn entry leaves nothing; the journal publishes on.
    let withdrawn = stage(serving, ledger(), 2, 0, placement);
    assert!(withdrawn.withdraw(serving));
    assert_eq!(withdrawn.fate(), OrderedJournalStagedFate::Withdrawn);
    publish_one(serving, ledger(), 2);
    assert_holds(serving, ledger(), 2);
    assert_holds(serving, transitions(), 1);
}

#[derive(Default)]
struct Follower {
    mandatory: bool,
    refuse: bool,
    /// Payload bytes of the one entry it supplies.
    bytes: usize,
    seen: Mutex<Option<OrderedJournalLead>>,
    fate: Mutex<Option<OrderedJournalFollowerFate>>,
}

impl OrderedJournalFollower for Follower {
    fn is_mandatory(&self) -> bool {
        self.mandatory
    }

    fn follow(
        &self,
        lead: &OrderedJournalLead,
    ) -> Result<Vec<(OrderedJournalName, Vec<u8>)>, OrderedJournalFollowerRefusal> {
        *self.seen.lock().unwrap() = Some(*lead);
        if self.refuse {
            return Err(OrderedJournalFollowerRefusal {
                detail: "lost head".to_owned(),
            });
        }
        let mut entry = payload(transitions(), 1);
        entry.resize(self.bytes.max(entry.len()), 0x3c);
        Ok(vec![(transitions(), entry)])
    }
    fn settle(&self, fate: OrderedJournalFollowerFate) {
        *self.fate.lock().unwrap() = Some(fate);
    }
}

#[test]
fn a_refusing_follower_writes_nothing_and_an_admitting_one_commits_with_its_lead() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("led-follower")
        .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let staged = stage(serving, ledger(), 1, 0, placement);
    let refusing = Arc::new(Follower {
        refuse: true,
        ..Follower::default()
    });
    let _scope = serving.scope_journal_follower(commits(), refusing.clone());
    let refused = serving.publish_led(commits(), lead(1, 0, placement), (7, [7; 32]), None);
    assert!(matches!(
        refused,
        Err(OrderedJournalBundleFailure::FollowerRefused { .. })
    ));
    assert_eq!(
        *refusing.fate.lock().unwrap(),
        Some(OrderedJournalFollowerFate::ProvenNoEffect)
    );
    assert_eq!(
        staged.fate(),
        OrderedJournalStagedFate::Staged,
        "the stage keeps waiting"
    );
    assert_holds(serving, commits(), 0);
    let admitting = Arc::new(Follower {
        mandatory: true,
        ..Follower::default()
    });
    let _scope = serving.scope_journal_follower(commits(), admitting.clone());
    let before = mutations(serving);
    serving
        .publish_led(commits(), lead(1, 0, placement), (7, [7; 32]), None)
        .expect("lead and follower commit");
    let after = mutations(serving);
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (1, 1),
        "one WAL member"
    );
    let seen = admitting
        .seen
        .lock()
        .unwrap()
        .expect("the follower saw its lead");
    assert_eq!(
        (seen.position, seen.owner_identity, seen.owner_digest),
        (1, 7, [7; 32])
    );
    assert!(matches!(
        &*admitting.fate.lock().unwrap(),
        Some(OrderedJournalFollowerFate::Committed(entries)) if entries.len() == 1
    ));
    assert_eq!(committed(&staged), 1);
    assert_holds(serving, transitions(), 1);
    assert_holds(serving, ledger(), 1);
}

#[test]
fn a_led_publication_beyond_one_batch_splits_into_two_members_without_poisoning() {
    // As in an Application Home, one batch is at most half a WAL segment, so
    // the largest lead always fits a segment beside its group.
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery_with_wal_segment_bytes(
        "led-split",
        std::num::NonZeroU64::new(64 << 20).unwrap(),
    )
    .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let limit = serving.ordered_journal_batch_bytes() as usize;
    let first = stage(serving, ledger(), 1, 40 << 10, placement);
    let second = stage(serving, ledger(), 2, 40 << 10, placement);
    // The lead fits one batch alone; with the staged prefix it does not.
    let before = mutations(serving);
    serving
        .publish_led(
            commits(),
            lead(1, limit - (64 << 10), placement),
            (1, [1; 32]),
            None,
        )
        .expect("an oversized led publication splits instead of failing");
    let after = mutations(serving);
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (2, 2),
        "prefix, then lead"
    );
    assert_eq!((committed(&first), committed(&second)), (1, 2));
    let head = serving.canonical_commits().unwrap().head().unwrap();
    assert_eq!(head.map(|entry| entry.position()), Some(1));
    // The Home keeps publishing and staging.
    let next = stage(serving, ledger(), 3, 0, placement);
    serving
        .publish_led(commits(), lead(2, 0, placement), (2, [2; 32]), None)
        .expect("the Home is not poisoned");
    assert_eq!(committed(&next), 3);
}

#[test]
fn a_split_led_publication_declines_a_follower_beyond_one_batch_and_keeps_its_committed_prefix() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery_with_wal_segment_bytes(
        "led-split-follower",
        std::num::NonZeroU64::new(64 << 20).unwrap(),
    )
    .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let limit = serving.ordered_journal_batch_bytes() as usize;
    let first = stage(serving, ledger(), 1, 40 << 10, placement);
    let second = stage(serving, ledger(), 2, 40 << 10, placement);
    // The lead fits one batch alone, but neither beside the staged prefix
    // nor beside its follower's entry.
    let follower = Arc::new(Follower {
        bytes: 64 << 10,
        ..Follower::default()
    });
    let _scope = serving.scope_journal_follower(commits(), follower.clone());
    let before = mutations(serving);
    // The lead names a position past the journal's head: the prefix is the
    // first member and commits; the lead, the second, refuses with no effect.
    let refused = serving.publish_led(
        commits(),
        lead(2, limit - (64 << 10), placement),
        (1, [1; 32]),
        None,
    );
    let Err(failure) = refused else {
        panic!("the lead's member refuses: {refused:?}");
    };
    assert!(failure.proven_no_effect(), "{failure:?}");
    let after = mutations(serving);
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (1, 1),
        "only the prefix member"
    );
    assert_eq!((committed(&first), committed(&second)), (1, 2));
    assert_eq!(
        *follower.fate.lock().unwrap(),
        Some(OrderedJournalFollowerFate::Declined),
        "a follower beyond one batch is declined, not written"
    );
    assert_holds(serving, commits(), 0);
    assert_holds(serving, transitions(), 0);
    // Neither the split nor the refusal poisons the Home.
    serving
        .publish_led(commits(), lead(1, 0, placement), (1, [1; 32]), None)
        .expect("the Home is not poisoned");
    assert_holds(serving, commits(), 1);
}

#[test]
fn mandatory_follower_cannot_be_shadowed_or_reused() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("scoped-led-follower")
        .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let outer = Arc::new(Follower {
        mandatory: true,
        ..Follower::default()
    });
    let inner = Arc::new(Follower {
        refuse: true,
        ..Follower::default()
    });
    let _outer_scope = serving.scope_journal_follower(commits(), outer.clone());
    {
        let _inner_scope = serving.scope_journal_follower(commits(), inner.clone());
        let refused = serving.publish_led(commits(), lead(1, 0, placement), (1, [1; 32]), None);
        assert!(matches!(
            refused,
            Err(OrderedJournalBundleFailure::FollowerRefused { .. })
        ));
        assert_holds(serving, commits(), 0);
    }
    serving
        .publish_led(commits(), lead(1, 0, placement), (1, [1; 32]), None)
        .expect("the remaining offer follows the lead");
    assert!(inner.seen.lock().unwrap().is_none());
    assert!(matches!(
        *outer.fate.lock().unwrap(),
        Some(OrderedJournalFollowerFate::Committed(_))
    ));
    assert_holds(serving, transitions(), 1);
    let second = serving.publish_led(commits(), lead(2, 0, placement), (2, [2; 32]), None);
    assert!(matches!(
        second,
        Err(OrderedJournalBundleFailure::FollowerRefused { .. })
    ));
    assert_holds(serving, commits(), 1);
}

#[test]
fn mandatory_follower_beyond_batch_limit_refuses_the_entire_member() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery_with_wal_segment_bytes(
        "mandatory-led-batch-limit",
        std::num::NonZeroU64::new(64 << 20).unwrap(),
    )
    .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let predecessor = stage(serving, ledger(), 1, 0, placement);
    let limit = serving.ordered_journal_batch_bytes() as usize;
    let follower = Arc::new(Follower {
        mandatory: true,
        bytes: 64 << 10,
        ..Follower::default()
    });
    let _scope = serving.scope_journal_follower(commits(), follower.clone());
    let before = mutations(serving);
    let result = serving.publish_led(
        commits(),
        lead(1, limit - (64 << 10), placement),
        (1, [1; 32]),
        None,
    );
    assert!(matches!(
        result,
        Err(OrderedJournalBundleFailure::FollowerRefused { .. })
    ));
    assert_eq!(mutations(serving), before);
    assert_eq!(predecessor.fate(), OrderedJournalStagedFate::Staged);
    assert_eq!(
        *follower.fate.lock().unwrap(),
        Some(OrderedJournalFollowerFate::ProvenNoEffect)
    );
    assert_holds(serving, commits(), 0);
    assert_holds(serving, transitions(), 0);
}

#[test]
fn mandatory_follower_refuses_a_full_stage_without_advancing_the_lead() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("mandatory-led-stage-limit")
        .expect("journal store");
    let serving = world.serving();
    let placement = world.placement();
    let maximum = worth_store::physical_runtime::MAXIMUM_STAGED_ENTRIES;
    let tickets: Vec<_> = (1..=maximum as u64)
        .map(|position| stage(serving, ledger(), position, 0, placement))
        .collect();
    let follower = Arc::new(Follower {
        mandatory: true,
        ..Follower::default()
    });
    let _scope = serving.scope_journal_follower(commits(), follower.clone());
    let before = mutations(serving);
    let result = serving.publish_led(commits(), lead(1, 0, placement), (1, [1; 32]), None);
    assert!(matches!(
        result,
        Err(OrderedJournalBundleFailure::FollowerRefused { .. })
    ));
    assert_eq!(mutations(serving), before);
    assert!(tickets
        .iter()
        .all(|ticket| ticket.fate() == OrderedJournalStagedFate::Staged));
    assert_eq!(
        *follower.fate.lock().unwrap(),
        Some(OrderedJournalFollowerFate::ProvenNoEffect)
    );
    assert_holds(serving, commits(), 0);
    assert_holds(serving, transitions(), 0);
}
