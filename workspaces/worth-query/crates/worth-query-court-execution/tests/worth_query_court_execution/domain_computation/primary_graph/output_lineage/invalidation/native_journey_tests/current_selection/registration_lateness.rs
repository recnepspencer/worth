//! A selection is late at birth unless its own commit published what it overlaid.
use super::*;

const OVERLAID: [u8; 32] = [1; 32];
const OTHER: [u8; 32] = [2; 32];
const OWN: u64 = 9;
const EARLIER: u64 = 8;

type Event = (u64, usize, Option<[u8; 32]>);

/// Each case lists (generation, slot, partition) publications of one source.
/// The reader saw the witness before event `observed_before`, overlaid
/// `OVERLAID`, and registers at generation `OWN`.
const CASES: &[(&str, &[Event], usize, bool)] = &[
    ("unchanged", &[(EARLIER, 0, Some(OVERLAID))], 1, false),
    (
        "own overlaid successor",
        &[(EARLIER, 0, Some(OVERLAID)), (OWN, 1, Some(OVERLAID))],
        1,
        false,
    ),
    (
        "own first publication",
        &[(OWN, 1, Some(OVERLAID))],
        0,
        false,
    ),
    (
        "other partition",
        &[(EARLIER, 0, Some(OVERLAID)), (OWN, 1, Some(OTHER))],
        1,
        true,
    ),
    (
        "other commit",
        &[(EARLIER, 0, Some(OVERLAID)), (EARLIER, 1, Some(OVERLAID))],
        1,
        true,
    ),
    (
        "readmission",
        &[(EARLIER, 0, Some(OVERLAID)), (OWN, 1, None)],
        1,
        true,
    ),
    (
        "intervening publication",
        &[
            (EARLIER, 0, Some(OVERLAID)),
            (EARLIER, 2, Some(OTHER)),
            (OWN, 1, Some(OVERLAID)),
        ],
        1,
        true,
    ),
    (
        "republication",
        &[
            (OWN, 0, Some(OVERLAID)),
            (OWN, 1, Some(OVERLAID)),
            (OWN, 0, Some(OVERLAID)),
        ],
        1,
        true,
    ),
];

#[test]
fn only_the_registrants_own_overlaid_publication_is_anticipated() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    world
        .application
        .with_host_advancement(|phase| {
            let (_, named_output) = primed_output(&phase, &world);
            let source = named_output.source_for_test();
            let occurrence = *named_output.coordinate_for_test().occurrence_for_test();
            let coordinate = |generation| ProductCoordinate::new_for_test(occurrence, generation);
            for (case, events, observed_before, late) in CASES {
                let published = events
                    .iter()
                    .map(|(generation, slot, partition)| {
                        let identity = RecordedSettlementIdentity::retain_for_test(
                            source,
                            coordinate(*generation),
                            *slot,
                        );
                        (identity, *partition)
                    })
                    .collect::<Vec<_>>();
                let actual = SourceInvalidationOwner::selection_lateness_for_test(
                    &published,
                    *observed_before,
                    &[OVERLAID],
                    coordinate(OWN),
                )
                .unwrap();
                assert_eq!(actual, *late, "{case}");
                lean_example(events, *observed_before, actual);
            }
        })
        .unwrap();
}

/// With WORTH_SELECTION_LEAN_REPLAY set, print each observed verdict as a
/// Lean `lateAtBirth` example over the same publication sequence.
fn lean_example(events: &[Event], observed_before: usize, late: bool) {
    if std::env::var_os("WORTH_SELECTION_LEAN_REPLAY").is_none() {
        return;
    }
    let event = |(generation, slot, partition): &Event| match partition {
        Some(partition) => format!(".placed {slot} 0 {generation} {}", partition[0]),
        None => format!(".readmission {slot} 0"),
    };
    let all = events.iter().map(event).collect::<Vec<_>>().join(", ");
    let seen = events[..observed_before]
        .iter()
        .map(event)
        .collect::<Vec<_>>()
        .join(", ");
    println!(
        "example : lateAtBirth (replayFamily 0 [{all}]) 0 ⟨(replayFamily 0 [{seen}]).current_output_publications 0, [{}]⟩ {OWN} = {late} := by decide",
        OVERLAID[0]
    );
}
