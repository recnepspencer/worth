use worth_store_physical_format::DurablePhysicalRootManifest;

use super::{SuccessorRootTransition, SuccessorRootTransitionDenial};
use crate::physical_runtime::durability::root_state::{MaterializedRoot, SynchronizedRootLineage};

fn root(generation: u64) -> DurablePhysicalRootManifest {
    DurablePhysicalRootManifest::builder(generation, 3, 2, 1)
        .admit()
        .unwrap()
}

fn synchronized(source_generation: u64, current_generation: u64) -> SynchronizedRootLineage {
    SynchronizedRootLineage {
        source_generation,
        current_generation,
    }
}

/// A root-replacing cutover: one delta over the materialized base retains
/// the base and materializes the successor once synchronization names both.
#[test]
fn one_delta_materializes_its_successor_retaining_the_base() {
    let base = MaterializedRoot::reopened_from_media(root(4));
    let mut transition = SuccessorRootTransition::from_materialized(&base);
    transition.apply_delta(&root(4), root(5)).unwrap();

    let successor = transition.materialize(synchronized(4, 5)).unwrap();
    assert_eq!(successor.base(), &base);
    let (materialized, retained) = successor.into_parts();
    assert_eq!(materialized.generation(), 5);
    assert_eq!(retained, root(4));
}

/// A checkpoint chain collapse: deltas apply in lineage order, the retained
/// predecessor is the last written root, and evidence naming any other
/// source or successor is refused before anything materializes.
#[test]
fn chain_collapse_materializes_only_against_its_exact_lineage() {
    let base = MaterializedRoot::reopened_from_media(root(10));
    let build = || {
        let mut transition = SuccessorRootTransition::from_materialized(&base);
        for generation in 10..13 {
            transition
                .apply_delta(&root(generation), root(generation + 1))
                .unwrap();
        }
        transition.retain_predecessor(root(11)).unwrap();
        transition
    };

    for wrong in [
        synchronized(12, 13),
        synchronized(11, 12),
        synchronized(10, 13),
    ] {
        assert!(matches!(
            build().materialize(wrong),
            Err(SuccessorRootTransitionDenial::EvidenceMismatch)
        ));
    }
    let (materialized, retained) = build()
        .materialize(synchronized(11, 13))
        .unwrap()
        .into_parts();
    assert_eq!((materialized.generation(), retained.generation()), (13, 11));
}

/// Lineage is validated before publication: a delta off the current
/// successor, a non-advancing delta, a predecessor outside the lineage and
/// an empty transition are each refused.
#[test]
fn broken_lineage_is_refused_before_materialization() {
    let base = MaterializedRoot::reopened_from_media(root(4));
    let mut transition = SuccessorRootTransition::from_materialized(&base);

    assert_eq!(
        transition.apply_delta(&root(5), root(6)),
        Err(SuccessorRootTransitionDenial::DeltaSourceIsNotSuccessor)
    );
    assert_eq!(
        transition.apply_delta(&root(4), root(4)),
        Err(SuccessorRootTransitionDenial::GenerationNotAdvanced)
    );
    transition.apply_delta(&root(4), root(5)).unwrap();
    assert_eq!(
        transition.retain_predecessor(root(5)),
        Err(SuccessorRootTransitionDenial::RetainedOutsideLineage)
    );
    assert_eq!(
        transition.retain_predecessor(root(3)),
        Err(SuccessorRootTransitionDenial::RetainedOutsideLineage)
    );
    assert!(matches!(
        SuccessorRootTransition::from_materialized(&base).materialize(synchronized(4, 5)),
        Err(SuccessorRootTransitionDenial::NoSuccessor)
    ));
}
