use super::*;
use crate::lineage::index::member_groups::{MemberTenure, MemberTenures};
use crate::lineage::index::retention::{compact_entry, compact_tenures, first_retained_commit};
use worth_foundational::facade::AggregateIdentity;

#[test]
fn predecessor_lookups_survive_btree_splits_at_promoted_separator_gaps() {
    let g = |n: u8| AggregateIdentity::from_bytes([n; 32]);
    let live = |n: u8| {
        NameState::Live(LiveName {
            target: PersistentNameTarget::Group { group: g(n) },
            carriers: Carriers::new(),
        })
    };
    let mut entry = NameEntry::born(
        CommitId(2),
        NameOrigin::Group {
            scheme_id: Some("s".into()),
        },
        LiveName {
            target: PersistentNameTarget::Group { group: g(1) },
            carriers: Carriers::new(),
        },
    );
    let mut epochs = HolderEpochs::default();
    let mut tenure = MemberTenure::new();
    for i in 1u64..=130 {
        let c = CommitId(i * 2);
        if i > 1 {
            entry.set_state(c, live(i as u8));
        }
        epochs.insert_epoch(c, LineageId(i));
        tenure.insert(c, Some(g(i as u8)));
    }
    assert!(entry.state_at(CommitId(1)).is_none());
    assert!(epochs.lineage_at(CommitId(1)).is_none());
    assert!(ordmap_prev(&tenure, &CommitId(1)).is_none());
    // Verify every exact commit AND every odd gap (including 67 after promoted key 66).
    for probe in 2u64..=261 {
        let expected_i = (probe / 2).min(130);
        let expected_c = CommitId(expected_i * 2);
        let (got_c, _) = entry
            .state_at(CommitId(probe))
            .expect("predecessor must never vanish across B-tree split");
        assert_eq!(got_c, expected_c, "NameEntry::state_at({probe})");
        assert_eq!(
            epochs.lineage_at(CommitId(probe)),
            Some(LineageId(expected_i)),
            "HolderEpochs::lineage_at({probe})"
        );
        assert_eq!(
            ordmap_prev(&tenure, &CommitId(probe)).map(|(c, _)| *c),
            Some(expected_c),
            "MemberTenure prev({probe})"
        );
        assert_eq!(
            first_retained_commit(&entry.timeline, CommitId(probe)),
            Some(expected_c),
            "first_retained_commit({probe})"
        );
    }
    // Unchanged floor before earliest commit returns None without rebuilding.
    assert!(compact_entry(&entry, CommitId(1)).is_none());
    let mut tenures = MemberTenures::new();
    tenures.insert("s".into(), tenure);
    assert!(compact_tenures(&tenures, CommitId(1)).is_none());
}

#[test]
fn losing_the_derived_row_replays_the_latest_selected_successor() {
    let group = |rank: u8| AggregateIdentity::from_bytes([rank; 32]);
    let key = |rank| PersistentNameKey::Group(group(rank));
    let replay = || {
        let mut row = NameEntry::born(
            CommitId(1),
            NameOrigin::Group {
                scheme_id: Some("assembly".into()),
            },
            LiveName {
                target: PersistentNameTarget::Group { group: group(1) },
                carriers: Carriers::new(),
            },
        );
        row.set_state(CommitId(2), NameState::Ended);
        row.add_edge(CommitId(2), key(2));
        row.add_edge(CommitId(4), key(3));
        row
    };
    let observed = |entry: &NameEntry, at| {
        let (since, state) = entry.state_at(CommitId(at)).unwrap();
        assert!(matches!(state, NameState::Ended));
        let [PersistentNameKey::Group(group)] = entry.selected_edges(since, CommitId(at)) else {
            panic!("the fold selects exactly one successor");
        };
        group.bytes()[0]
    };
    let live = replay();
    let earlier = observed(&live, 3);
    let chosen = observed(&live, 5);
    assert_eq!((earlier, chosen), (2, 3));
    drop(live);

    let rebuilt = replay();
    let reopened = observed(&rebuilt, 5);
    assert_eq!(reopened, 3);
    let compacted = compact_entry(&rebuilt, CommitId(5));
    assert_eq!(observed(compacted.as_ref().unwrap_or(&rebuilt), 5), 3);
}

/// A row rebuilt from lineage events, in any order and with duplicates, selects
/// the successors of the latest event at or before each basis, unless that event
/// precedes the ending. Written for the Lean conformance executable
/// (`NamingMerge.lineage_replay_exact`) to `naming_replay.ndjson` under
/// `WORTH_SEMANTIC_GIT_TRACE_DIR`.
#[test]
fn a_rebuilt_row_selects_the_latest_successors_of_its_events() {
    let group = |rank: u64| AggregateIdentity::from_bytes([rank as u8; 32]);
    let (mut seed, mut trace) = (0x11e4_a6e0_u64, String::new());
    let mut below = |bound: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % bound
    };
    for _ in 0..600 {
        let events: Vec<(u64, u64)> = (0..below(7))
            .map(|_| (1 + below(5), 1 + below(4)))
            .collect();
        let target = PersistentNameTarget::Group { group: group(9) };
        let origin = NameOrigin::Group { scheme_id: None };
        let live = LiveName {
            target,
            carriers: Carriers::new(),
        };
        let mut row = NameEntry::born(CommitId(1), origin, live);
        for (commit, successor) in &events {
            row.add_edge(
                CommitId(*commit),
                PersistentNameKey::Group(group(*successor)),
            );
        }
        let mut selections = Vec::new();
        for (since, basis) in (0..7).flat_map(|since| (0..7).map(move |basis| (since, basis))) {
            let selected: Vec<u64> = (row.selected_edges(CommitId(since), CommitId(basis)).iter())
                .map(|key| match key {
                    PersistentNameKey::Group(group) => u64::from(group.bytes()[0]),
                    other => panic!("only groups were added: {other:?}"),
                })
                .collect();
            let latest = events
                .iter()
                .map(|event| event.0)
                .filter(|at| *at <= basis)
                .max();
            let named = |at| {
                events
                    .iter()
                    .filter(move |event| Some(event.0) == at)
                    .map(|e| e.1)
            };
            let expected: std::collections::BTreeSet<u64> =
                named(latest.filter(|at| *at >= since)).collect();
            assert_eq!(selected, expected.into_iter().collect::<Vec<_>>());
            selections.push(format!("[{since},{basis},{selected:?}]"));
        }
        let events: Vec<String> = events.iter().map(|(c, s)| format!("[{c},{s}]")).collect();
        let (events, selections) = (events.join(","), selections.join(","));
        trace.push_str(&format!(
            "{{\"events\":[{events}],\"selected\":[{selections}]}}\n"
        ));
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(
            std::path::Path::new(&dir).join("naming_replay.ndjson"),
            trace,
        )
        .unwrap();
    }
}
