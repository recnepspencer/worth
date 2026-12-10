//! The shared schema-law vocabulary: graph law ordinals fit a `u16` seen
//! set without collisions, and each law names the breach it is refused with.
use std::collections::BTreeSet;

use worth_id::TableId;
use worth_value::{ContinuityRule, DeleteRule, GraphBreach, GraphLaw, MergeLaw};

const EVERY_LAW: [GraphLaw; 13] = [
    GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    },
    GraphLaw::Acyclic,
    GraphLaw::NoSelfEdge,
    GraphLaw::UniqueEdge,
    GraphLaw::OnDelete(DeleteRule::Detach),
    GraphLaw::CrossContext,
    GraphLaw::Symmetric,
    GraphLaw::Orbit,
    GraphLaw::OrbitLimit(4),
    GraphLaw::SamePartition,
    GraphLaw::MinReachability(1),
    GraphLaw::ReachableFrom(TableId::new(2)),
    GraphLaw::Owned,
];

#[test]
fn graph_law_ordinals_are_distinct_and_fit_a_u16_seen_set() {
    let ordinals: BTreeSet<u8> = EVERY_LAW.iter().map(|law| law.ordinal()).collect();
    assert_eq!(ordinals.len(), EVERY_LAW.len());
    assert!(ordinals.iter().all(|ordinal| *ordinal < 16));
    let payload_free = GraphLaw::OnDelete(DeleteRule::Block).ordinal();
    assert_eq!(
        payload_free,
        GraphLaw::OnDelete(DeleteRule::Cascade).ordinal()
    );
}

#[test]
fn every_law_names_the_breach_its_refusal_reports() {
    let breach = |law: GraphLaw| law.breach();
    assert_eq!(breach(GraphLaw::UniqueEdge), GraphBreach::Uniqueness);
    assert_eq!(
        breach(GraphLaw::OnDelete(DeleteRule::Block)),
        GraphBreach::BlockedDelete
    );
    assert_eq!(breach(GraphLaw::OrbitLimit(3)), GraphBreach::Orbit);
    assert_eq!(
        breach(GraphLaw::ReachableFrom(TableId::new(1))),
        GraphBreach::MinReachability
    );
    let breaches: BTreeSet<GraphBreach> = EVERY_LAW.iter().map(|law| law.breach()).collect();
    assert_eq!(breaches.len(), 10, "every breach is reachable from a law");
    let names: BTreeSet<&str> = breaches.iter().map(|breach| breach.name()).collect();
    assert_eq!(names.len(), breaches.len());
    assert!(names.iter().all(|name| name
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte == b'-')));
}

#[test]
fn undeclared_continuity_and_merge_laws_default_to_anchor_and_three_way() {
    assert_eq!(ContinuityRule::default(), ContinuityRule::Anchor);
    assert_eq!(MergeLaw::default(), MergeLaw::ThreeWay);
}
