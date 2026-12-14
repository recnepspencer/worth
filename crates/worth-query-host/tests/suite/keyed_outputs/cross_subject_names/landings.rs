//! A draft takes several commits and lands as one. Each slot must continue
//! the lineage the draft gave it, whatever else leaves under the same key.
use super::*;
use std::collections::BTreeMap;
use worth_query_host::Resolutions;

mod returning;

pub(super) type Plans<'a> = &'a [(usize, &'a str)];
pub(super) type Names = BTreeMap<String, EntityName>;

/// Drafts `steps` over shelves that hold `plans`, once in an adopted gesture
/// and once on a merged branch. `check` gets the landed world and the names
/// after each commit, as `shelf/key`. Every landed name is the draft's.
pub(super) fn landings(
    plans: &[&str],
    steps: &[(&[usize], Plans<'_>)],
    check: impl Fn(&World, &[Names]),
) {
    let w = setup(&RamDisk::new(), plans);
    let gesture = w.s.begin_gesture().unwrap();
    let mut names = vec![w.names()];
    for (gone, plans) in steps {
        w.redraft(&gesture, gone, plans).unwrap();
        names.push(named(&gesture.pin().unwrap()));
    }
    gesture.adopt().unwrap();
    assert_eq!(w.names(), *names.last().unwrap());
    check(&w, &names);

    let w = setup(&RamDisk::new(), plans);
    let mut names = vec![w.names()];
    let draft = w.fork();
    for (gone, plans) in steps {
        w.change(gone, plans).unwrap();
        names.push(w.names());
    }
    w.s.branches().switch(MAIN).unwrap();
    w.diverge();
    w.land(draft);
    assert_eq!(w.names(), *names.last().unwrap());
    check(&w, &names);
}

/// Lands what `drafted` made beside what `main` made meanwhile, once from an
/// adopted gesture and once from a merged branch, whose preview must agree.
/// `check` gets the names each commit of the draft left, and why it did not
/// land, if so. Nothing has changed then.
pub(super) fn beside(
    start: &[&str],
    drafted: &[Plans<'_>],
    main: &[Plans<'_>],
    check: impl Fn(&World, &[Names], Result<(), &'static str>),
) {
    let w = setup(&RamDisk::new(), start);
    let gesture = w.s.begin_gesture().unwrap();
    let mut names = vec![w.names()];
    for plans in drafted {
        w.redraft(&gesture, &[], plans).unwrap();
        names.push(named(&gesture.pin().unwrap()));
    }
    for plans in main {
        w.plan(plans).unwrap();
    }
    let before = w.s.pin().unwrap().commit();
    let landed = match gesture.adopt() {
        Ok(_) => Ok(()),
        refused => Err(refusal(refused)),
    };
    assert_eq!(w.s.pin().unwrap().commit() == before, landed.is_err());
    check(&w, &names, landed);

    let w = setup(&RamDisk::new(), start);
    let draft = w.fork();
    let mut names = vec![w.names()];
    for plans in drafted {
        w.plan(plans).unwrap();
        names.push(w.names());
    }
    w.s.branches().switch(MAIN).unwrap();
    w.diverge();
    for plans in main {
        w.plan(plans).unwrap();
    }
    let before = w.s.pin().unwrap().commit();
    let choices = Resolutions::new();
    let landed = match w.s.branches().preview_merge(draft, &choices) {
        Ok(_) => {
            w.land(draft);
            Ok(())
        }
        previewed => {
            let merged = w.s.branches().merge_branch(draft, &choices, None, None);
            let previewed = refusal(previewed.map(drop));
            assert_eq!(previewed, refusal(merged));
            assert_eq!(w.s.pin().unwrap().commit(), before);
            Err(previewed)
        }
    };
    check(&w, &names, landed);
}

#[test]
fn a_restored_parcel_on_another_shelf_keeps_its_name() {
    for (from, to) in [(0, 1), (1, 0)] {
        let mut plans = ["", ""];
        plans[from] = "here=thing";
        let there: Plans<'_> = &[(to, "there=thing")];
        landings(&plans, &[(&[from], &[]), (&[], there)], |w, names| {
            let name = names[0][&format!("{from}/here")];
            assert_eq!(w.name(to as u64, "there"), name);
            assert_eq!(w.now(name), [format!("{to}/there")]);
        });
    }
}

#[test]
fn a_restored_parcel_keeps_its_name_when_both_shelves_stay() {
    for (from, to) in [(0, 1), (1, 0), (0, 0)] {
        let mut plans = ["", ""];
        plans[from] = "here=thing";
        let there: Plans<'_> = &[(to, "there=thing")];
        let steps: &[(&[usize], Plans<'_>)] = &[(&[], &[(from, "")]), (&[], there)];
        landings(&plans, steps, |w, names| {
            let name = names[0][&format!("{from}/here")];
            assert_eq!(w.name(to as u64, "there"), name);
            assert_eq!(w.now(name), [format!("{to}/there")]);
        });
    }
}

/// The last plan has no birth, so only the parcel itself keeps the name.
#[test]
fn a_restored_parcel_keeps_its_name_once_its_plan_no_longer_states_it() {
    for (from, to) in [(0, 1), (1, 0), (0, 0)] {
        let mut plans = ["", ""];
        plans[from] = "here=thing";
        let restored: Plans<'_> = &[(to, "there=thing")];
        let silent: Plans<'_> = &[(to, "there")];
        let steps: &[(&[usize], Plans<'_>)] =
            &[(&[], &[(from, "")]), (&[], restored), (&[], silent)];
        landings(&plans, steps, |w, names| {
            let name = names[0][&format!("{from}/here")];
            assert_eq!(w.name(to as u64, "there"), name);
            assert_eq!(w.now(name), [format!("{to}/there")]);
        });
    }
}

#[test]
fn halves_of_a_siblings_parcel_never_continue_the_shelfs_own_equal_key() {
    let halves: Plans<'_> = &[(0, "x<out#1 y<out#2"), (1, "")];
    landings(
        &["out=a", "out=b"],
        &[(&[], &[(0, "")]), (&[], halves)],
        |w, names| {
            assert!(w.now(names[0]["0/out"]).is_empty());
            assert_eq!(w.now(names[0]["1/out"]), ["0/x", "0/y"]);
        },
    );
}

#[test]
fn halves_of_a_later_parcel_never_continue_the_earlier_one_under_its_key() {
    let steps: &[(&[usize], Plans<'_>)] = &[
        (&[], &[(0, "")]),
        (&[], &[(0, "out=b")]),
        (&[], &[(0, "x<out#1 y<out#2")]),
    ];
    landings(&["out=a"], steps, |w, names| {
        assert!(w.now(names[0]["0/out"]).is_empty());
        assert_eq!(w.now(names[2]["0/out"]), ["0/x", "0/y"]);
    });
}

#[test]
fn a_split_lands_whole_when_one_side_has_retired() {
    let split: Plans<'_> = &[(0, ""), (1, "l<w#1"), (2, "r<w#2")];
    landings(
        &["w=first", "", ""],
        &[(&[], split), (&[], &[(1, "")])],
        |w, names| {
            assert_eq!(w.now(names[0]["0/w"]), ["2/r"]);
            assert!(w.now(names[1]["1/l"]).is_empty());
        },
    );
    let split: Plans<'_> = &[(0, ""), (1, "a<w#1"), (2, "b<w#2"), (3, "c<w#3")];
    landings(
        &["w=first", "", "", ""],
        &[(&[], split), (&[], &[(3, "")])],
        |w, names| {
            assert_eq!(w.now(names[0]["0/w"]), ["1/a", "2/b"]);
            assert!(w.now(names[1]["3/c"]).is_empty());
        },
    );
}

#[test]
fn a_merge_lands_beside_an_unrelated_parcel_leaving_under_its_parents_key() {
    let moved: Plans<'_> = &[(0, ""), (1, "out=b k2=new")];
    let merged: Plans<'_> = &[(0, "m<out+k2"), (1, "")];
    landings(
        &["out=a", "out=b k=old"],
        &[(&[], moved), (&[], merged)],
        |w, names| {
            assert!(w.now(names[0]["0/out"]).is_empty());
            assert!(w.now(names[0]["1/k"]).is_empty());
            assert_eq!(w.now(names[0]["1/out"]), ["0/m"]);
            assert_eq!(w.now(names[1]["1/k2"]), ["0/m"]);
        },
    );
}

#[test]
fn a_parcel_that_moved_before_it_was_split_lands_with_its_lineage() {
    for to in [0, 1] {
        let mut moved = [(0, ""), (1, "")];
        moved[to].1 = "there=thing";
        let halves: Plans<'_> = &[(0, "x<there#1 y<there#2"), (1, "")];
        let across: Plans<'_> = &[(0, ""), (1, "x<there#1 y<there#2")];
        let steps: &[(&[usize], Plans<'_>)] = &[(&[], &moved), (&[], [halves, across][to])];
        landings(&["here=thing", ""], steps, |w, names| {
            let ends = ["x", "y"].map(|key| format!("{to}/{key}"));
            assert_eq!(w.now(names[0]["0/here"]), ends);
        });
    }
}

/// The draft moved the parcel and split it there; main only dropped it.
#[test]
fn a_parcel_main_dropped_still_lands_the_split_a_draft_gave_it_elsewhere() {
    let w = setup(&RamDisk::new(), &["here=thing", "", ""]);
    let name = w.name(0, "here");
    let draft = w.fork();
    w.plan(&[(0, ""), (1, "there=thing")]).unwrap();
    w.plan(&[(1, "x<there#1"), (2, "y<there#2")]).unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.plan(&[(0, "")]).unwrap();
    w.land(draft);
    assert_eq!(w.now(name), ["1/x", "2/y"]);
}
