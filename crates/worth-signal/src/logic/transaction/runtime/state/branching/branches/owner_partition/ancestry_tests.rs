use super::{BranchManager, SignalBranchId, SignalOwnerMetadataState};

#[test]
fn ancestry_visits_only_the_descendants_parent_chain() {
    let mut metadata =
        SignalOwnerMetadataState::from_manager(&mut BranchManager::<(), (), ()>::new());
    let [root, mid, leaf, sibling] = [0, 1, 2, 3].map(SignalBranchId);
    metadata.record_fork_child(root, mid);
    metadata.record_fork_child(mid, leaf);
    metadata.record_fork_child(root, sibling);
    for id in 4..68 {
        metadata.record_fork_child(sibling, SignalBranchId(id));
        metadata.record_fork_child(mid, SignalBranchId(id + 64));
    }
    assert_eq!(metadata.check_branch_ancestor(mid, leaf), (true, 1));
    assert_eq!(metadata.check_branch_ancestor(root, leaf), (true, 2));
    assert_eq!(metadata.check_branch_ancestor(sibling, leaf), (false, 2));
    assert_eq!(metadata.check_branch_ancestor(leaf, root), (false, 0));

    metadata.remove_fork_child(root, sibling);
    assert_eq!(metadata.check_branch_ancestor(root, sibling), (false, 0));
    assert_eq!(metadata.check_branch_ancestor(root, leaf), (true, 2));
}
