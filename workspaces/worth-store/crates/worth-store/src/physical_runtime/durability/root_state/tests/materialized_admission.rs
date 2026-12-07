use worth_store_physical_format::{CheckpointRootBasis, DurablePhysicalRootManifest};

use super::{plan_extent_copy, truncate_wal_below};
use crate::physical_runtime::durability::root_state::MaterializedRoot;

fn materialized(generation: u64, tree_identity: u64) -> MaterializedRoot {
    MaterializedRoot::reopened_from_media(
        DurablePhysicalRootManifest::builder(generation, tree_identity, 2, 1)
            .admit()
            .unwrap(),
    )
}

/// An extent copy reads its source from the exact materialized root it was
/// admitted over.
#[test]
fn extent_copy_source_is_the_admitted_materialized_root() {
    let root = materialized(7, 3);
    let source = plan_extent_copy(&root);

    assert_eq!(source.generation(), 7);
    assert_eq!(source.manifest(), root.manifest());
}

/// WAL truncation covers only a checkpoint that certified exactly the
/// materialized root: another generation or another tree is refused.
#[test]
fn wal_truncation_covers_only_the_materialized_checkpoint_root() {
    let bound = truncate_wal_below(&materialized(7, 3));

    assert!(bound.covers_checkpoint_root(CheckpointRootBasis::new(7, 3)));
    assert!(!bound.covers_checkpoint_root(CheckpointRootBasis::new(8, 3)));
    assert!(!bound.covers_checkpoint_root(CheckpointRootBasis::new(6, 3)));
    assert!(!bound.covers_checkpoint_root(CheckpointRootBasis::new(7, 4)));
}
