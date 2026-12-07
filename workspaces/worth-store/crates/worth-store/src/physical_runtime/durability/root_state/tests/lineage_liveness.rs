use super::DurableLineageLiveness;

/// A long superseded lineage (the `#956` shape: hundreds of intermediate
/// roots) with one reader pin: liveness names only the pinned generation,
/// and range queries visit only live generations, not the lineage.
#[test]
fn pinned_generation_is_live_alone_in_a_long_lineage() {
    let mut lineage = DurableLineageLiveness::default();
    lineage.hold(1);
    lineage.hold(337);
    assert!(lineage.release(1));

    assert!(lineage.is_live(337));
    assert!((1..=600).filter(|g| *g != 337).all(|g| !lineage.is_live(g)));
    assert_eq!(lineage.first_live_in(2..=599), Some(337));
    assert_eq!(lineage.first_live_in(338..=600), None);
    assert_eq!(
        lineage.live_in(1..=600).into_iter().collect::<Vec<_>>(),
        [337]
    );
    assert_eq!(lineage.live_generations(), 1);
}

/// A generation is retired the moment its last hold releases; earlier
/// releases of a shared generation keep it live.
#[test]
fn last_release_retires_the_generation_immediately() {
    let mut lineage = DurableLineageLiveness::default();
    lineage.hold(42);
    lineage.hold(42);

    assert!(!lineage.release(42));
    assert!(lineage.is_live(42));
    assert!(lineage.release(42));
    assert!(!lineage.is_live(42));
    assert_eq!(lineage.first_live_in(..), None);
    // A release with no hold left neither panics nor resurrects it.
    assert!(!lineage.release(42));
    assert!(!lineage.is_live(42));
}
