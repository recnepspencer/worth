//! The lane reuse rule replays `release_vector` of
//! `specs/lean/reusable_bridge_lane`: only a verifiably idle lane state within
//! the lease, history and pool bounds is retained, and each refusal names the
//! first disqualifying fact.
use super::*;

const IDLE: LaneIdleFacts = LaneIdleFacts {
    poisoned: false,
    runtime_present: true,
    owner_services_sealed: false,
    pending_observations: false,
    in_flight_requests: 0,
    unsettled_request: false,
    foreign_state: false,
    retained_history: 1,
};

#[test]
fn release_retains_only_verifiably_idle_lanes_within_bounds() {
    use LaneDiscard::*;
    let cases = [
        (IDLE, 1, 0, LaneRelease::Retained),
        (IDLE, 63, 3, LaneRelease::Retained),
        (
            LaneIdleFacts {
                in_flight_requests: 1,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(InFlightRequest),
        ),
        (
            LaneIdleFacts {
                unsettled_request: true,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(UnsettledRequest),
        ),
        (
            LaneIdleFacts {
                foreign_state: true,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(ForeignState),
        ),
        (IDLE, 64, 0, LaneRelease::Discarded(LeaseCapacity)),
        (
            LaneIdleFacts {
                retained_history: 64,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(HistoryCapacity),
        ),
        (IDLE, 1, 4, LaneRelease::Discarded(PoolFull)),
        (
            LaneIdleFacts {
                poisoned: true,
                in_flight_requests: 1,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(Poisoned),
        ),
        (
            LaneIdleFacts {
                pending_observations: true,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(PendingObservations),
        ),
        (
            LaneIdleFacts {
                runtime_present: false,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(NoRuntime),
        ),
        (
            LaneIdleFacts {
                owner_services_sealed: true,
                ..IDLE
            },
            1,
            0,
            LaneRelease::Discarded(SealedRuntime),
        ),
    ];
    for (facts, served_leases, idle_lanes, expected) in cases {
        assert_eq!(
            release_decision(facts, served_leases, idle_lanes),
            expected,
            "{facts:?} after {served_leases} leases with {idle_lanes} idle"
        );
    }
}
