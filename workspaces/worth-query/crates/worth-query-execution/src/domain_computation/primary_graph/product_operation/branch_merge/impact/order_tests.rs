//! Families are affected after every family whose output they read, whatever
//! order a program declares them in.
use super::affected_in_order;

fn affected(direct: &[Vec<usize>], consumes: &[Vec<usize>]) -> Vec<bool> {
    affected_in_order(direct, &|at: usize| consumes[at].clone().into_iter())
}

#[test]
fn a_family_declared_before_the_family_it_reads_is_affected_through_it() {
    // Family 0 reads family 1's output; only family 1 sees the change.
    assert_eq!(
        affected(&[vec![], vec![3]], &[vec![1], vec![]]),
        [true, true]
    );
}

#[test]
fn a_family_declared_after_the_family_it_reads_is_affected_through_it() {
    assert_eq!(
        affected(&[vec![3], vec![]], &[vec![], vec![0]]),
        [true, true]
    );
}

#[test]
fn a_family_that_reads_no_changed_family_is_not_affected() {
    assert_eq!(
        affected(&[vec![3], vec![]], &[vec![], vec![]]),
        [true, false]
    );
}

#[test]
fn families_that_read_each_other_are_all_affected_once_one_is() {
    let consumes = [vec![1], vec![0], vec![0], vec![], vec![3], vec![5]];
    assert_eq!(
        affected(
            &[vec![], vec![2], vec![], vec![], vec![], vec![]],
            &consumes
        ),
        [true, true, true, false, false, false]
    );
    assert_eq!(
        affected(&[vec![], vec![], vec![], vec![], vec![], vec![]], &consumes),
        [false, false, false, false, false, false]
    );
}
