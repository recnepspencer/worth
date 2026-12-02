//! As-of-time answers over every frontier a Home published (`AsOfPrefixClosed`),
//! as an index and through a memory World. The Directory counterparts are in
//! `owner_evidence/publication_time.rs`.
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use worth_execution::time::{ControlledTime, TimeSampler};
use worth_execution::ExecutionRequest;
use worth_foundational::time::{AttestedTime, ClockSourceIdentity, TimeSourceEpoch};

mod conformance_trace;

const EPOCH: u64 = 3;

fn at(epoch: u64, nanos: u64) -> AttestedTime {
    AttestedTime::new(nanos, TimeSourceEpoch::new(ClockSourceIdentity::new(epoch)))
}

fn index(published: &[(u64, u64, u64)]) -> HomeFrontierIndex {
    let mut index = HomeFrontierIndex::default();
    for &(epoch, sequence, observed) in published {
        let root = PublishedFrontierRoot::new(sequence * 100, None);
        index.publish(sequence, at(epoch, observed), root).unwrap();
    }
    index
}

/// The answering sequence, with every frontier but `pruned` retained.
fn answer(
    index: &HomeFrontierIndex,
    time: AttestedTime,
    pruned: &[u64],
) -> Result<u64, AsOfTimeDenial> {
    index
        .resolve_at_time(time, |frontier| !pruned.contains(&frontier.sequence()))
        .map(|frontier| {
            assert_eq!(frontier.root().commit_ordinal(), frontier.sequence() * 100);
            frontier.sequence()
        })
}

#[test]
fn a_time_before_the_epochs_first_frontier_has_no_answer() {
    let index = index(&[(EPOCH, 4, 100), (EPOCH, 5, 200)]);
    assert_eq!(
        answer(&index, at(EPOCH, 99), &[]),
        Err(AsOfTimeDenial::NoFrontierBeforeTime)
    );
    assert_eq!(answer(&index, at(EPOCH, 100), &[]), Ok(4));
}

#[test]
fn equal_effective_times_answer_the_highest_sequence() {
    let index = index(&[
        (EPOCH, 1, 100),
        (EPOCH, 2, 200),
        (EPOCH, 3, 200),
        (EPOCH, 4, 200),
        (EPOCH, 5, 300),
    ]);
    assert_eq!(answer(&index, at(EPOCH, 200), &[]), Ok(4));
    assert_eq!(answer(&index, at(EPOCH, 299), &[]), Ok(4));
    assert_eq!(answer(&index, at(EPOCH, 199), &[]), Ok(1));
}

#[test]
fn a_time_under_another_clock_epoch_is_incomparable() {
    let index = index(&[(EPOCH, 1, 100), (EPOCH + 1, 2, 50), (EPOCH, 3, 120)]);
    assert_eq!(
        answer(&index, at(EPOCH + 2, 100), &[]),
        Err(AsOfTimeDenial::IncomparableTimeEpoch)
    );
    // Each epoch answers from its own frontiers only, whatever came between.
    assert_eq!(answer(&index, at(EPOCH, 119), &[]), Ok(1));
    assert_eq!(answer(&index, at(EPOCH, 500), &[]), Ok(3));
    assert_eq!(answer(&index, at(EPOCH + 1, 500), &[]), Ok(2));
    assert_eq!(
        answer(&index, at(EPOCH + 1, 49), &[]),
        Err(AsOfTimeDenial::NoFrontierBeforeTime)
    );
}

#[test]
fn a_pruned_answer_is_refused_and_never_replaced_by_an_older_survivor() {
    let index = index(&[(EPOCH, 1, 100), (EPOCH, 2, 200), (EPOCH, 3, 300)]);
    let asked = Mutex::new(Vec::new());
    let refused = index.resolve_at_time(at(EPOCH, 250), |frontier| {
        asked.lock().unwrap().push(frontier.sequence());
        frontier.sequence() != 2
    });
    assert_eq!(
        refused,
        Err(AsOfTimeDenial::HistoryUnavailable { sequence: 2 })
    );
    assert_eq!(
        *asked.lock().unwrap(),
        [2],
        "retention is asked only about the answer"
    );
    // The survivors around the hole still answer their own times.
    assert_eq!(answer(&index, at(EPOCH, 150), &[2]), Ok(1));
    assert_eq!(answer(&index, at(EPOCH, 300), &[2]), Ok(3));
}

#[test]
fn a_time_at_or_after_the_newest_frontier_answers_the_newest() {
    let index = index(&[(EPOCH, 7, 100), (EPOCH, 9, 200)]);
    assert_eq!(answer(&index, at(EPOCH, 200), &[]), Ok(9));
    assert_eq!(answer(&index, at(EPOCH, u64::MAX), &[]), Ok(9));
}

#[test]
fn a_clock_that_steps_back_keeps_the_last_effective_time() {
    let mut index = index(&[(EPOCH, 1, 100), (EPOCH, 2, 40), (EPOCH, 3, 90)]);
    // Sequences 2 and 3 were observed earlier than 1 but published after it.
    assert_eq!(
        answer(&index, at(EPOCH, 99), &[]),
        Err(AsOfTimeDenial::NoFrontierBeforeTime)
    );
    assert_eq!(answer(&index, at(EPOCH, 100), &[]), Ok(3));
    let repeated = PublishedFrontierRoot::new(1, None);
    assert_eq!(
        index.publish(3, at(EPOCH, 500), repeated),
        Err(FrontierOutOfSequence)
    );
    assert_eq!(answer(&index, at(EPOCH, 500), &[]), Ok(3));
}

/// Retention over a substitute physical owner holding one chosen frontier.
#[derive(Debug, Clone, Default)]
struct PinnedPositions(Arc<Mutex<BTreeSet<u64>>>);

impl PinnedPositions {
    fn manifest(position: u64) -> HomeRootManifest {
        let pointer = PhysicalRootPointer::from_retention_owner(1, position);
        HomeRootManifest::seal(
            worth_foundational::facade::HomeIncarnation::initial(),
            1,
            HomeFrontierComponents {
                native_root: pointer,
                world_root: pointer,
                signal_root: pointer,
                product_map_root: pointer,
            },
            [6; 32],
        )
    }
}

impl RuntimeWorldRetentionPort for PinnedPositions {
    fn capture_and_pin_frontier(
        &self,
        _: PinSpec,
    ) -> Result<PinnedFrontierLease, RetentionPortDenial> {
        unreachable!("the court chooses the pinned positions")
    }
    fn expire_lease(&self, _: PinId) -> Result<LeaseTransition, RetentionPortDenial> {
        unreachable!("the court chooses the pinned positions")
    }
    fn lease_state(&self, _: PinId) -> Option<LeaseState> {
        None
    }
    fn read_pinned_manifest(&self, pin: PinId) -> Result<HomeRootManifest, RetentionPortDenial> {
        self.pinned_manifest(pin)
    }
    fn live_pins_after(
        &self,
        after: Option<PinId>,
        maximum: std::num::NonZeroUsize,
    ) -> Result<FrontierPinPage, RetentionPortDenial> {
        let pinned = self.0.lock().unwrap();
        let mut pins: Vec<PinId> = pinned
            .iter()
            .map(|position| PinId::from_retention_owner(*position))
            .filter(|pin| after.is_none_or(|after| *pin > after))
            .collect();
        pins.truncate(maximum.get());
        let next = (pins.len() == maximum.get()).then(|| *pins.last().unwrap());
        Ok(FrontierPinPage::from_owner(pins, next))
    }
    fn pinned_manifest(&self, pin: PinId) -> Result<HomeRootManifest, RetentionPortDenial> {
        Ok(Self::manifest(pin.ordinal()))
    }
    fn settle_drained(&self) -> Result<usize, RetentionPortDenial> {
        Ok(0)
    }
}

#[test]
fn a_memory_world_answers_the_frontier_its_publications_left_at_each_time() {
    let time = Arc::new(ControlledTime::with_source_identity(
        10,
        ClockSourceIdentity::new(EPOCH),
    ));
    let clock = RuntimeWorldClock::new(Arc::new(TimeSampler::new(time.clone())));
    let mut court =
        crate::court::ordinary_context::CompositeSupplyChainCourt::compile_with_clock(clock);
    let pins = PinnedPositions::default();
    court
        .world
        .install_frontier_retention(Arc::new(pins.clone()))
        .unwrap();
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let second = |seconds: u64| at(EPOCH, seconds * 1_000_000_000);

    let root = court.bootstrap();
    assert_eq!(
        court.world.frontier_at_time(&request, second(10)),
        Err(FrontierAtTimeDenial::AsOf(
            AsOfTimeDenial::IncomparableTimeEpoch
        )),
        "nothing is published yet"
    );
    let first = court.publish_cargo(&root, "5");
    let head = court.observe(&root);
    time.advance(Duration::from_secs(10));
    let next = court.publish_cargo(&head, "6");
    let newest = court.observe(&head);

    let resolved = court.world.frontier_at_time(&request, second(25)).unwrap();
    assert_eq!(
        resolved.root().commit_ordinal(),
        newest.selected_commit().ordinal()
    );
    assert_eq!(resolved.effective_time(), second(20).unix_nanos());
    // The first frontier answered t=15, but nothing retains it any more.
    let superseded = Err(FrontierAtTimeDenial::AsOf(
        AsOfTimeDenial::HistoryUnavailable { sequence: 1 },
    ));
    assert_eq!(
        court.world.frontier_at_time(&request, second(15)),
        superseded
    );
    // A pin on it makes the same time answerable; a pin elsewhere does not.
    pins.0.lock().unwrap().insert(77);
    assert_eq!(
        court.world.frontier_at_time(&request, second(15)),
        superseded
    );
    pins.0.lock().unwrap().insert(1);
    let pinned = court.world.frontier_at_time(&request, second(15)).unwrap();
    assert_eq!(
        pinned.root().commit_ordinal(),
        head.selected_commit().ordinal()
    );
    drop((root, first, head, next, newest));
    court.finish();
}

/// S14b on Memory: frontiers published at one wall time answer the last of them;
/// once that answer is reclaimed its time is refused even while an older frontier
/// is pinned; and a clock stepped back keeps the last effective time.
#[test]
fn a_memory_world_answers_a_tie_by_its_last_frontier_and_never_an_older_one() {
    let time = Arc::new(ControlledTime::with_source_identity(
        10,
        ClockSourceIdentity::new(EPOCH),
    ));
    let clock = RuntimeWorldClock::new(Arc::new(TimeSampler::new(time.clone())));
    let mut court =
        crate::court::ordinary_context::CompositeSupplyChainCourt::compile_with_clock(clock);
    let pins = PinnedPositions::default();
    court
        .world
        .install_frontier_retention(Arc::new(pins.clone()))
        .unwrap();
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let second = |seconds: u64| at(EPOCH, seconds * 1_000_000_000);
    let answer = |seconds| court.world.frontier_at_time(&request, second(seconds));

    let root = court.bootstrap();
    let mut trace = super::frontier_trace::FrontierTrace::new();
    let first = court.publish_cargo(&root, "5");
    trace.publish(10);
    let once = court.observe(&root);
    let second_published = court.publish_cargo(&once, "6");
    trace.publish(10);
    let tied = court.observe(&once);
    trace.read(10, 0, answer(10));
    let answered = answer(10).expect("the newest of the tie answers");
    assert_eq!(answered.sequence(), 2);
    assert_eq!(
        answered.root().commit_ordinal(),
        tied.selected_commit().ordinal()
    );

    time.advance(Duration::from_secs(10));
    let third = court.publish_cargo(&tied, "7");
    trace.publish(20);
    let later = court.observe(&tied);
    pins.0.lock().unwrap().insert(1);
    trace.read(10, 1, answer(10));
    assert_eq!(
        answer(10),
        Err(FrontierAtTimeDenial::AsOf(
            AsOfTimeDenial::HistoryUnavailable { sequence: 2 }
        )),
        "the pinned older frontier never stands in"
    );
    pins.0.lock().unwrap().insert(2);
    trace.read(15, 2, answer(15));
    let pinned = answer(15).expect("the pinned tie answers again");
    assert_eq!(
        pinned.root().commit_ordinal(),
        tied.selected_commit().ordinal()
    );

    time.step_wall_back(Duration::from_secs(15));
    let fourth = court.publish_cargo(&later, "8");
    trace.publish(5);
    let newest = court.observe(&later);
    trace.read(20, 2, answer(20));
    trace.read(5, 0, answer(5));
    trace.write("attested_time_memory");
    let latched = answer(20).expect("the newest frontier answers");
    assert_eq!(latched.sequence(), 4);
    assert_eq!(latched.effective_time(), second(20).unix_nanos());
    assert_eq!(
        latched.root().commit_ordinal(),
        newest.selected_commit().ordinal()
    );
    assert_eq!(
        answer(5),
        Err(FrontierAtTimeDenial::AsOf(
            AsOfTimeDenial::NoFrontierBeforeTime
        )),
        "the stepped-back frontier keeps the time it latched"
    );
    drop((
        root,
        first,
        once,
        second_published,
        tied,
        third,
        later,
        fourth,
        newest,
    ));
    court.finish();
}
