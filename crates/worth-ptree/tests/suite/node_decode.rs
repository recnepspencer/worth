//! A node rebuilt from a page is refused unless it could be a tree node, so
//! a store never hands the tree an unsearchable node.
use worth_ptree::{Child, Count, Error, Node};

type Leaf = Node<u32, (), Count, u8>;

fn child(first: u32, len: usize) -> Child<u32, (), Count, u8> {
    Child::cold(first, len, Count::new(len as u64), 0)
}

#[test]
fn a_decoded_leaf_must_hold_one_to_thirty_two_ascending_entries() {
    assert_eq!(Leaf::leaf(Vec::new()).err(), Some(Error::MalformedNode));
    assert_eq!(
        Leaf::leaf(vec![(2, ()), (1, ())]).err(),
        Some(Error::MalformedNode)
    );
    assert_eq!(
        Leaf::leaf(vec![(1, ()), (1, ())]).err(),
        Some(Error::MalformedNode)
    );
    assert_eq!(
        Leaf::leaf((0..33).map(|key| (key, ())).collect()).err(),
        Some(Error::MalformedNode)
    );
    let leaf = Leaf::leaf((0..32).map(|key| (key, ())).collect()).expect("a full leaf");
    assert_eq!((leaf.len(), leaf.summary().get()), (32, 32));
}

#[test]
fn a_decoded_branch_must_link_ascending_non_empty_children_whose_lengths_sum() {
    assert_eq!(Leaf::branch(Vec::new()).err(), Some(Error::MalformedNode));
    assert_eq!(
        Leaf::branch(vec![child(5, 3), child(1, 3)]).err(),
        Some(Error::MalformedNode)
    );
    assert_eq!(
        Leaf::branch(vec![child(1, 3), child(5, 0)]).err(),
        Some(Error::MalformedNode)
    );
    assert_eq!(
        Leaf::branch(vec![child(1, usize::MAX), child(5, 1)]).err(),
        Some(Error::MalformedNode)
    );
    assert_eq!(
        Leaf::branch((0..33).map(|first| child(first, 1)).collect()).err(),
        Some(Error::MalformedNode)
    );
    let branch = Leaf::branch(vec![child(1, 20), child(40, 22)]).expect("a branch");
    assert_eq!(
        (branch.len(), branch.summary().get()),
        (42, 42),
        "length and summary come from the children"
    );
}
