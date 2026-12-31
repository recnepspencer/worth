use super::*;

#[derive(Clone, Copy)]
enum Order {
    Earlier,
    Later,
    Together,
    LoanBeforeSupplier,
    ReleaseBeforeSupplier,
}
use Order::{Earlier, Later, LoanBeforeSupplier, ReleaseBeforeSupplier, Together};

const SPLIT: &str = "k:1<q#1 n:2<q#2";
const MERGE: &str = "k:1<a+b";

#[test]
fn earlier_split_cannot_borrow_unrelated_sides() {
    exchange(Earlier, "q:3=old", SPLIT, "p:4=new", "k:1<p#1 n:2<p#2");
}

#[test]
fn later_split_cannot_take_unrelated_sides() {
    exchange(Later, "q:3=old", SPLIT, "p:4=new", "k:1<p#1 n:2<p#2");
}

#[test]
fn a_third_subject_supplies_the_new_split_parent() {
    exchange(Together, "q:3=old", SPLIT, "p:4=new", "k:1<p#1 n:2<p#2");
}

#[test]
fn a_reused_split_parent_key_still_consumes_the_new_life() {
    exchange(Together, "q:3=old", SPLIT, "q:4=new", SPLIT);
}

#[test]
fn earlier_merge_cannot_borrow_an_unrelated_merge() {
    exchange(Earlier, "a:3=a b:4=b", MERGE, "c:5=c d:6=d", "k:1<c+d");
}

#[test]
fn later_merge_cannot_take_an_unrelated_merge() {
    exchange(Later, "a:3=a b:4=b", MERGE, "c:5=c d:6=d", "k:1<c+d");
}

#[test]
fn a_third_subject_supplies_the_new_merge_parents() {
    exchange(Together, "a:3=a b:4=b", MERGE, "c:5=c d:6=d", "k:1<c+d");
}

#[test]
fn reused_merge_keys_still_consume_the_new_lives() {
    exchange(Together, "a:3=a b:4=b", MERGE, "a:5=c b:6=d", MERGE);
}

#[test]
fn split_loan_waits_for_the_last_rank_to_release_the_parent() {
    exchange(LoanBeforeSupplier, "q:3=old", SPLIT, "q:4=new", SPLIT);
}

#[test]
fn released_sides_wait_for_the_last_rank_to_release_the_parent() {
    exchange(ReleaseBeforeSupplier, "q:3=old", SPLIT, "q:4=new", SPLIT);
}

#[test]
fn merge_loan_waits_for_the_last_rank_to_release_the_parents() {
    exchange(
        LoanBeforeSupplier,
        "a:3=a b:4=b",
        MERGE,
        "a:5=c b:6=d",
        MERGE,
    );
}

#[test]
fn released_merge_waits_for_the_last_rank_to_release_the_parents() {
    exchange(
        ReleaseBeforeSupplier,
        "a:3=a b:4=b",
        MERGE,
        "a:5=c b:6=d",
        MERGE,
    );
}

#[test]
fn split_sides_do_not_supply_a_missing_parent() {
    exchange(Together, "q:3=old", SPLIT, "", "k:1<p#1 n:2<p#2");
}

#[test]
fn equal_merge_arity_does_not_supply_a_missing_parent() {
    exchange(Together, "a:3=a b:4=b", MERGE, "", "k:1<a+d");
}

#[test]
fn a_sibling_can_continue_the_same_settled_split_and_merge() {
    for order in [Earlier, Later, Together] {
        exchange(order, "q:3=old", SPLIT, "", SPLIT);
        exchange(order, "a:3=a b:4=b", MERGE, "", MERGE);
    }
}

// Disjoint footprints let all three subjects publish in one wave.
// Overlapping footprints force the two rank directions separately.
fn exchange(
    order: Order,
    roots: &'static str,
    old: &'static str,
    parents: &'static str,
    incoming: &'static str,
) {
    let (arrival, original, supplier) = match order {
        Earlier => (0, 1, 0),
        Later => (1, 0, 1),
        Together | LoanBeforeSupplier => (0, 1, 2),
        ReleaseBeforeSupplier => (1, 0, 2),
    };
    let disk = RamDisk::new();
    let home = worth_query_open::HomeBuilder::<Mounting>::new(RamMedia::new(&disk), config())
        .bind_footprint(Member::POSITION, 1, move |rank| {
            Footprint::Keys(vec![match order {
                Earlier | Later | LoanBeforeSupplier | ReleaseBeforeSupplier => 0,
                Together => rank,
            }])
        })
        .bind_row_producer::<Mount>(move |r, id, rows| {
            let step = r.read_field(id, Member::BIAS)?;
            let plan = match (r.read_field(id, Member::POSITION)?, step) {
                (who, 0) if who == original => roots,
                (who, 1) if who == original => old,
                (who, 1) if who == supplier => parents,
                (who, 2) if who == arrival => incoming,
                _ => "",
            };
            lay::<_, AssemblyNames, Stud>(rows, plan, |_, position| NewStud { position })?;
            Ok(step)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let (members, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let frame = d.insert(Frame { revision: 0 })?;
            let mut members = Vec::new();
            for position in 0..=2 {
                members.push(d.insert(Member {
                    frame,
                    position,
                    bias: 0,
                })?);
            }
            Ok(members)
        })
        .and_then(Acted::executed)
        .unwrap();
    let advance = |step| {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            for &id in &members {
                d.set(id, Member::BIAS, step)?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
    };
    advance(1).unwrap();
    let before = s.pin().unwrap();
    let mut previous = Vec::new();
    let mut inputs = Vec::new();
    for row in before.query(Studs).unwrap().rows() {
        let id = row.id().unwrap();
        let name = before.name_of(id.id()).unwrap().unwrap();
        if before.row(id).unwrap().position <= 2 {
            previous.push((id.id(), name));
        } else {
            inputs.push(name);
        }
    }
    assert_eq!(inputs.len(), parents.split_whitespace().count());
    assert_eq!(previous.len(), old.split_whitespace().count());
    let outcome = advance(2);
    if parents.is_empty() && old != incoming {
        assert_eq!(outcome.unwrap_err().spec().code, "REL_NAMING");
        assert_eq!(
            s.pin().unwrap().query(Studs).unwrap().rows().len(),
            previous.len()
        );
        return;
    }
    outcome.unwrap();
    let after = s.pin().unwrap();
    let mut result = Vec::new();
    for row in after.query(Studs).unwrap().rows() {
        let id = row.id().unwrap().id();
        result.push((id, after.name_of(id).unwrap().unwrap()));
    }
    assert_eq!(result.len(), previous.len());
    if inputs.is_empty() {
        assert_eq!(result, previous);
        return;
    }
    let mut expected: Vec<_> = result.iter().map(|(id, _)| *id).collect();
    expected.sort();
    for parent in inputs {
        let mut descendants = match after
            .resolve_name(parent, NameSelection::AllDescendants)
            .unwrap()
        {
            ResolvedName::Exact(id) => vec![id],
            ResolvedName::Plural(ids) => ids,
            other @ (ResolvedName::Retired { .. } | ResolvedName::Ambiguous { .. }) => {
                panic!("missing successors for {parent:?}: {other:?}")
            }
        };
        descendants.sort();
        assert_eq!(descendants, expected);
    }
    for (id, name) in result {
        assert!(previous
            .iter()
            .all(|&(prior, old)| prior != id && old != name));
    }
}
