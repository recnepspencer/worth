//! A settled row's own outputs, such as the key of an index over several of
//! its fields, are no more told to a writer who may not see it than the row is.
use super::*;
use worth_query_host::DerivedReport;
use worth_query_ops::OpsCommittedExt;
use worth_query_ops::OpsReadExt;

/// What the writer is told of changing one inspector and adding another, and
/// how many assignments the author then finds in the hidden review.
fn inspected(within_reach: bool, cold: bool) -> ((u8, DerivedReport), usize) {
    let disk = RamDisk::new();
    let (mut home, mut author) = open(&disk);
    let (root, inspector, review) = edit(&author, |d| {
        let d = d.in_scope(OWNERS[0]);
        let container = d.insert(Container { size: 1 })?;
        let root = d.insert(Root { container })?;
        let elsewhere = d.insert(Root { container })?;
        let inspector = d.insert(Inspector { root, grade: 1 })?;
        let root_of_review = if within_reach { root } else { elsewhere };
        let review = d.in_scope(DENIED).insert(Review {
            root: root_of_review,
        })?;
        Ok((root, inspector, review))
    });
    if cold {
        drop(author);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        home.close().unwrap();
        drop(home);
        (home, author) = open(&disk);
    }
    let who = entrant(&home, "writer");
    grant(
        &home,
        ("writer on main", who),
        OWNER,
        GrantTarget::Branch(MAIN),
    );
    let own = GrantTarget::Scope(OWNERS[0]);
    grant(&home, ("writer in own", who), OWNER, own);
    let writer = home.session(who).unwrap();
    let acted = writer.act(Run::fresh(who, Approve {}), |d, _| {
        d.set(inspector, Inspector::GRADE, 2)?;
        d.in_scope(OWNERS[0]).insert(Inspector { root, grade: 3 })
    });
    let (_, committed) = acted.and_then(Acted::executed).unwrap();
    let pin = author.pin().unwrap();
    let page = pin
        .pairs::<Assign>(worth_query_ops::PairQuery::Right(review))
        .unwrap();
    let mut grades: Vec<_> = (page.complete().unwrap().iter())
        .map(|row| row.1.decode().unwrap().grade)
        .collect();
    grades.sort_unstable();
    assert_eq!(grades, if within_reach { vec![2, 3] } else { vec![] });
    ((committed.attempts(), committed.derived()), grades.len())
}

#[test]
fn a_receipt_counts_no_index_key_of_a_row_settled_from_a_hidden_one() {
    for cold in [false, true] {
        let [near, far] = [true, false].map(|within_reach| inspected(within_reach, cold));
        assert_eq!((near.1, far.1), (2, 0));
        assert_eq!(near.0, far.0, "cold: {cold}");
    }
}
