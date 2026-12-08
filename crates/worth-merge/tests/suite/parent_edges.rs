//! Which parent a commit's change is taken against.
use worth_merge::{select_parent, CommitParentEdge, Error};

#[test]
fn the_parent_a_change_is_taken_against_is_one_the_commit_has() {
    for parents in 0..=2 {
        for named in [None, Some(0), Some(1), Some(2), Some(u8::MAX)] {
            let selected = select_parent(parents, named);
            match (parents, named) {
                (0, _) => assert_eq!(selected, Err(Error::RootCommit)),
                (1, None) | (1 | 2, Some(0)) => {
                    assert_eq!(selected, Ok(CommitParentEdge::Mainline));
                }
                (2, None) => assert_eq!(selected, Err(Error::ParentNotNamed)),
                (2, Some(1)) => assert_eq!(selected, Ok(CommitParentEdge::MergedSource)),
                (_, Some(index)) => {
                    assert_eq!(selected, Err(Error::NoSuchParent { index }));
                }
                _ => unreachable!("no commit has more parents"),
            }
        }
    }
}
