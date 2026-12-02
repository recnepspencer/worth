//! A durable World's publication index lives in its occurrences: the reopened
//! Home answers each time exactly as the Home that published did.
use super::super::frontier_trace::FrontierTrace;
use super::*;
use std::time::Duration;
use worth_foundational::time::{AttestedTime, ClockSourceIdentity, TimeSourceEpoch};

fn second(seconds: u64) -> AttestedTime {
    let source = ClockSourceIdentity::new(super::super::artifact_source::CLOCK_SOURCE);
    AttestedTime::new(seconds * 1_000_000_000, TimeSourceEpoch::new(source))
}

fn answers(
    world: &RuntimeWorldOwner<(), (), (), (), ()>,
    request: &ExecutionRequest<'_, '_>,
) -> Vec<Result<PublishedFrontier, FrontierAtTimeDenial>> {
    [0, 9, 10, 15, 20, 30, 40, 99]
        .map(|seconds| world.frontier_at_time(request, second(seconds)))
        .to_vec()
}

#[test]
fn a_reopened_home_answers_each_time_from_its_recorded_occurrences() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut journey =
        Journey::from_fixture(super::super::artifact_source::Fixture::journal(&request));
    let root = match journey.fixture.offer(&request, "primary") {
        WorldDurableBootstrapOutcome::Performed(value) => value.product_branch().clone(),
        other => panic!("real bootstrap: {other:?}"),
    };
    let clock = journey.fixture.clock.clone();
    let head = |journey: &Journey| {
        journey
            .fixture
            .world
            .observation_port()
            .observe_root_product_branch()
            .unwrap()
    };
    // Observed at 10s, then 20s, then after a step back to 5s, then unreadable.
    clock.advance(Duration::from_secs(10));
    journey.advance(&request, root, 2);
    clock.advance(Duration::from_secs(10));
    let before = head(&journey);
    journey.advance(&request, before, 2);
    clock.step_wall_back(Duration::from_secs(15));
    let before = head(&journey);
    journey.advance(&request, before, 2);
    let last_timed = head(&journey).selected_commit().ordinal();
    clock.set_wall_available(false);
    let before = head(&journey);
    journey.advance(&request, before, 2);
    let untimed = head(&journey).selected_commit().ordinal();
    assert_ne!(
        untimed, last_timed,
        "a World without a wall reading still publishes"
    );

    let live = answers(&journey.fixture.world, &request);
    let before_first = Err(FrontierAtTimeDenial::AsOf(
        AsOfTimeDenial::NoFrontierBeforeTime,
    ));
    let unretained = |sequence| {
        Err(FrontierAtTimeDenial::AsOf(
            AsOfTimeDenial::HistoryUnavailable { sequence },
        ))
    };
    assert_eq!(live[..2], [before_first, before_first]);
    assert_eq!(live[2], unretained(1));
    assert_eq!(live[3], unretained(1));
    let newest = live[4].expect("the newest frontier answers its latched time");
    assert_eq!(newest.sequence(), 4);
    assert_eq!(newest.effective_time(), second(20).unix_nanos());
    assert_eq!(newest.root().commit_ordinal(), untimed);
    assert!(newest.root().occurrence_digest().is_some());
    assert!(live[4..].iter().all(|answer| *answer == live[4]));

    let reopened = journey.fixture.reopen(&request);
    assert_eq!(answers(&reopened.world, &request), live);
    // A publication after reopening is the next frontier of the same index.
    let mut journey = Journey::from_fixture(reopened);
    journey.fixture.clock.advance(Duration::from_secs(30));
    let before = head(&journey);
    journey.advance(&request, before, 2);
    let resolved = journey
        .fixture
        .world
        .frontier_at_time(&request, second(30))
        .unwrap();
    assert_eq!(resolved.sequence(), 5);
    assert_eq!(
        journey.fixture.world.frontier_at_time(&request, second(29)),
        unretained(4)
    );
    journey.fixture.finish(&request);
}

/// S14b on Directory: frontiers published at one wall time answer the last of
/// them; once that answer is reclaimed its times are refused, never answered by
/// an older survivor; a clock stepped back keeps the last effective time; and
/// after a reboot the reopened Home answers every time the same.
#[test]
fn frontiers_at_one_time_answer_the_last_of_them_through_a_reboot() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut journey =
        Journey::from_fixture(super::super::artifact_source::Fixture::journal(&request));
    let root = match journey.fixture.offer(&request, "primary") {
        WorldDurableBootstrapOutcome::Performed(value) => value.product_branch().clone(),
        other => panic!("real bootstrap: {other:?}"),
    };
    let clock = journey.fixture.clock.clone();
    let head = |journey: &Journey| {
        journey
            .fixture
            .world
            .observation_port()
            .observe_root_product_branch()
            .unwrap()
    };
    let at = |journey: &Journey, seconds| {
        journey
            .fixture
            .world
            .frontier_at_time(&request, second(seconds))
    };
    let mut trace = FrontierTrace::new();
    clock.advance(Duration::from_secs(10));
    journey.advance(&request, root, 2);
    trace.publish(10);
    for _ in 0..2 {
        let before = head(&journey);
        journey.advance(&request, before, 2);
        trace.publish(10);
    }
    trace.read(10, 0, at(&journey, 10));
    let tied = at(&journey, 10).expect("the newest of the tie answers");
    assert_eq!(tied.sequence(), 3);
    assert_eq!(
        tied.root().commit_ordinal(),
        head(&journey).selected_commit().ordinal()
    );

    clock.advance(Duration::from_secs(10));
    let before = head(&journey);
    journey.advance(&request, before, 2);
    trace.publish(20);
    clock.step_wall_back(Duration::from_secs(15));
    let before = head(&journey);
    journey.advance(&request, before, 2);
    trace.publish(5);
    for seconds in [5, 10, 19, 20] {
        trace.read(seconds, 0, at(&journey, seconds as u64));
    }
    let unretained = Err(FrontierAtTimeDenial::AsOf(
        AsOfTimeDenial::HistoryUnavailable { sequence: 3 },
    ));
    assert_eq!(at(&journey, 10), unretained);
    assert_eq!(at(&journey, 19), unretained);
    assert_eq!(
        at(&journey, 5),
        Err(FrontierAtTimeDenial::AsOf(
            AsOfTimeDenial::NoFrontierBeforeTime
        )),
        "the stepped-back frontier keeps the time it latched"
    );
    let newest = at(&journey, 20).expect("the newest frontier answers");
    assert_eq!(newest.sequence(), 5);
    assert_eq!(newest.effective_time(), second(20).unix_nanos());

    let live = answers(&journey.fixture.world, &request);
    clock.reboot_epoch();
    let reopened = journey.fixture.reopen(&request);
    assert_eq!(answers(&reopened.world, &request), live);
    trace.reopen();
    for seconds in [5, 10, 19, 20] {
        trace.read(
            seconds,
            0,
            reopened
                .world
                .frontier_at_time(&request, second(seconds as u64)),
        );
    }
    trace.write("attested_time_journal");
    reopened.finish(&request);
}
