//! A stud handed down to an earlier member, in a gesture or on a branch,
//! orders its reader behind the earlier member once it lands. A member at
//! or after the reader's own rank, the reader itself included, cannot have
//! published the stud by the time the reader runs.
use super::*;
use worth_query_host::{Resolutions, MAIN};

/// Stud `a` leaves member `from`, member 0 publishes it again and member 1
/// hosts on it, landed by adopting a gesture or merging a branch. The
/// reader's output, which is the stud's length.
fn hand_down(from: usize, gesture: bool) -> Result<u64, Error> {
    let mut plans = ["", "", ""];
    plans[from] = "a:5=s";
    let w = setup(&RamDisk::new(), &plans);
    let a = w.stud("a");
    let steps = [
        [(from, Edit::Plan(""))],
        [(0, Edit::Plan("a:7=s"))],
        [(1, Edit::Host(Some(a)))],
    ];
    if gesture {
        let who = w.s.principal();
        let g = w.s.begin_gesture()?;
        for [(at, edit)] in &steps {
            g.act::<Build, _>(Run::Fresh, who, None, |d| match edit {
                Edit::Plan(plan) => d.set(w.members[*at], Member::PLAN, text(plan)),
                Edit::Host(host) => d.set(w.members[*at], Member::HOST, *host),
                Edit::Bias(_) | Edit::Blind(_) => unreachable!(),
            })
            .and_then(Acted::executed)?;
        }
        g.adopt()?;
    } else {
        let branches = w.s.branches();
        let source = branches.create("hand-down").unwrap();
        branches.switch(source).unwrap();
        for step in &steps {
            w.edit(step)?;
        }
        assert_eq!(w.output(1), 7);
        branches.switch(MAIN).unwrap();
        branches.merge_branch(source, &Resolutions::new(), None, None)?;
    }
    // The stud keeps its id from the first publisher to the last.
    assert_eq!(w.stud("a"), a);
    Ok(w.output(1))
}

#[test]
fn a_stud_handed_down_from_a_later_member_orders_its_reader_through_adoption() {
    for from in [1, 2] {
        assert_eq!(hand_down(from, true).unwrap(), 7, "from {from}");
    }
}

#[test]
fn a_stud_handed_down_from_a_later_member_orders_its_reader_through_a_merge() {
    for from in [1, 2] {
        assert_eq!(hand_down(from, false).unwrap(), 7, "from {from}");
    }
}
